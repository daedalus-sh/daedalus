// The page's side of an action: `operation` is what every function in
// server/ is, and the controller answers it (agent/src/service/web/operations.rs),
// asked through this page's client (client/types.ts).
//
// Without the server: a read answers what the app kept, where the action's
// declaration allows it; a change is refused before it is sent, and none waits
// to be sent later. Whether the server is there is decided by `look` alone, so
// one lost answer never flips the page.
//
// Bootstrap permissions inform the UI only. The receiver must authorize each
// operation again.
import { ControllerError } from './client/error.ts'
import { client } from './client/index.ts'
import {
  away,
  here,
  lastHeard,
  linkNow,
  onLink,
  opened,
  settled,
  showedKept,
  signedOut,
  updated,
} from './client/link.ts'
import type { Answer, Question, Trouble } from './client/types.ts'

export { ControllerError } from './client/error.ts'

const version = 1
const timeout = 15_000
/** A read this old asks whether the server is there at all. */
const SLOW_MS = 4_000
/** One lost answer is not a server gone: it is asked again after this. */
const AGAIN_MS = 1_500
/** How often it is asked when nothing else has, and while it is away. */
const QUIET_MS = 15_000
const AWAY_MS = [3_000, 3_000, 5_000, 5_000, 10_000]

type Mode = 'R' | 'W'
type Session = {
  revision: string
  allowed: ReadonlySet<string>
  /** Everything this server has, said to an app: its screens may be newer. */
  offers: ReadonlySet<string> | null
  /** One computer keeps this home by itself: it has one page (routes/start.tsx). */
  ownHome: boolean
  /** A server without a domain: whether its first page is the one to begin with. Else null. */
  begins: boolean | null
  /** What all of it was read from, to tell a change. */
  said: string
}
let session: Session | undefined

/** An app carries its own pages, so it can go on with a server that changed. */
const isApp = () => client.computer !== null || client.phone !== null

const field = (v: unknown, name: string): unknown =>
  typeof v === 'object' && v !== null ? (v as Record<string, unknown>)[name] : undefined

/** The answer's body, or why there is none. */
function read({ status, body }: Answer): unknown {
  if (status === 401) throw new ControllerError('sign-in')
  if (status === 403) throw new ControllerError('denied')
  if (status === 412 || status === 426) throw new ControllerError('stale')
  if (status < 200 || status > 299) {
    // A failed operation says why in one fixed sentence (operations.rs
    // `OpError`), so a write it answered is not one whose outcome is unknown.
    const error = field(body, 'error')
    if (typeof error === 'string' && error !== '') throw new ControllerError('refused', error)
    throw new ControllerError('unavailable')
  }
  if (body === undefined) throw new ControllerError('invalid')
  return body
}

const names = (v: unknown): ReadonlySet<string> | null =>
  Array.isArray(v) && v.every((k: unknown) => typeof k === 'string') ? new Set<string>(v) : null

function toSession(info: unknown): Session {
  if (field(info, 'signedIn') === false && !globalThis.location?.pathname.startsWith('/access'))
    throw new ControllerError('sign-in')
  if (field(info, 'version') !== version) throw new ControllerError('stale')
  const revision = field(info, 'revision')
  const allowed = names(field(info, 'allowed'))
  if (typeof revision !== 'string' || !revision || !allowed) throw new ControllerError('invalid')
  const offers = names(field(info, 'offers'))
  const begun = field(info, 'begins')
  const begins = typeof begun === 'boolean' ? begun : null
  const said = JSON.stringify([
    revision,
    [...allowed],
    offers && [...offers],
    field(info, 'as'),
    begins,
  ])
  return { revision, allowed, offers, ownHome: field(info, 'ownHome') === true, begins, said }
}

export const isOwnHome = (): boolean => session?.ownHome === true
/** Whether this home has the page of its first apps, and whether to begin there. */
export const hasStart = (): boolean => isOwnHome() || (session?.begins ?? null) !== null
export const beginsAtStart = (): boolean => session?.begins === true

/** Ask who may do what, and begin anew with the answer. */
export async function bootstrap(within = timeout) {
  session = undefined
  session = toSession(read(await client.bootstrap(AbortSignal.timeout(within))))
  here()
}

/** Begin with what the app kept: the pages open without waiting for anyone. */
export async function openKept(): Promise<void> {
  const kept = await client.kept?.bootstrap().catch(() => null)
  if (!kept || session) return
  try {
    session = toSession(read(kept))
    opened()
  } catch {
    // Kept by another version of this app: it is as if there were none.
  }
}

/** Why this answer is none at all. Null when it is one. */
function troubleOf({ status, trouble }: Answer): Trouble | null {
  if (trouble) return trouble
  // The proxy's own words for a server that is off or starting.
  if (status === 502 || status === 503 || status === 504) return 'server'
  return null
}

/** Nothing came. In an app out of sight that says nothing of the server. */
const NOTHING: Answer = { status: 0, body: undefined }
const outOfSight = () => typeof document !== 'undefined' && document.hidden
const lost = (): Answer => ({
  ...NOTHING,
  trouble: globalThis.navigator?.onLine === false ? 'offline' : 'server',
})

let looking: Promise<void> | undefined
let lookAgain = false

/** Ask whether the server is there, once for everyone who wonders. */
export function look(): Promise<void> {
  looking ??= lookNow().finally(() => {
    looking = undefined
  })
  return looking
}

async function lookNow() {
  for (let second = false; ; second = true) {
    // Silence for this long needs no second look.
    const patience = AbortSignal.timeout(8_000)
    const answer = await client.bootstrap(patience).catch(lost)
    if (answer.status === 0 && !answer.trouble) return
    const trouble = troubleOf(answer)
    if (trouble === null) return arrived(answer)
    const sure =
      second ||
      patience.aborted ||
      linkNow().at !== 'here' ||
      trouble === 'offline' ||
      trouble === 'removed'
    if (sure) {
      if (outOfSight() && linkNow().at === 'here') return
      if (trouble === 'removed') session = undefined
      return away(trouble)
    }
    await new Promise((done) => setTimeout(done, AGAIN_MS))
  }
}

function arrived(answer: Answer) {
  let next: Session
  try {
    next = toSession(read(answer))
  } catch (e) {
    const code = e instanceof ControllerError ? e.code : 'unavailable'
    if (code === 'sign-in') {
      session = undefined
      if (isApp()) away('removed')
      else signedOut()
    } else if (code === 'stale') updated()
    // An answer that is not the server's: something stands in its place.
    else away('server')
    return
  }
  // A browser's page is the old version's: it is loaded again, not mended.
  if (session && !isApp() && session.revision !== next.revision) return updated()
  if (session?.said !== next.said) session = next
  here()
}

/** Keep looking, for as long as the page is open. */
export function keepLooking(): void {
  let missed = 0
  let timer: ReturnType<typeof setTimeout> | undefined
  const again = () => {
    clearTimeout(timer)
    const { at } = linkNow()
    const fine = at === 'here' || at === 'updated'
    timer = setTimeout(
      () => void turn(),
      fine ? QUIET_MS : AWAY_MS[Math.min(missed, AWAY_MS.length - 1)],
    )
    missed = fine ? 0 : missed + 1
  }
  /** `told`: something says it may have changed, so what was heard before does not count. */
  const turn = async (told = false) => {
    const quiet = Date.now() - (lastHeard() ?? 0) >= QUIET_MS
    if (!outOfSight() && (told || linkNow().at !== 'here' || quiet)) await look()
    if (lookAgain) {
      lookAgain = false
      return turn(true)
    }
    again()
  }
  // Something changed: another network, or the page is seen again.
  const now = () => {
    if (outOfSight()) return
    missed = 0
    if (looking) lookAgain = true
    else void turn(true)
  }
  for (const event of ['online', 'offline', 'daedalus:look']) window.addEventListener(event, now)
  document.addEventListener('visibilitychange', now)
  void look().then(again)
}

/** The answer the app kept for this question, or null. */
async function fromKept(id: string, input: unknown): Promise<{ value: unknown } | null> {
  if (!client.kept || !session) return null
  const { revision } = session
  const kept = await client.kept
    .ask({ id, version, requestId: crypto.randomUUID(), revision, input })
    .catch(() => null)
  if (kept?.status !== 200 || field(kept.body, 'version') !== version) return null
  if (!Object.hasOwn(kept.body as object, 'value')) return null
  if (kept.asOf !== undefined) showedKept(kept.asOf)
  return { value: field(kept.body, 'value') }
}

const awayError = () => new ControllerError('away', undefined, linkNow().trouble ?? 'server')

type Options<I> = { signal?: AbortSignal } & ([I] extends [undefined]
  ? { data?: undefined }
  : { data: I })

/** One action, as a page calls it. */
type Operation<I, O> = (
  ...args: [I] extends [undefined] ? [options?: Options<I>] : [options: Options<I>]
) => Promise<O>

function mayAsk(id: string): Session {
  if (!session) throw new ControllerError('stale')
  if (session.offers && !session.offers.has(id)) throw new ControllerError('update')
  if (!session.allowed.has(id)) throw new ControllerError('denied')
  return session
}

/** Ask, and stop waiting once the server is known to be away. */
async function send(question: Question, signal: AbortSignal): Promise<Answer> {
  let gaveUp: () => void = () => undefined
  const gone = new Promise<Answer>((done) => {
    gaveUp = onLink(() => {
      const { at, trouble } = linkNow()
      if (at === 'away') done({ ...NOTHING, trouble: trouble ?? 'server' })
    })
  })
  const slow = setTimeout(() => void look(), SLOW_MS)
  try {
    return await Promise.race([client.ask(question, signal), gone])
  } finally {
    clearTimeout(slow)
    gaveUp()
  }
}

export function operation<I, O>(id: string, mode: Mode): Operation<I, O> {
  if (!/^[a-z][a-z0-9_.]*$/.test(id)) throw new ControllerError('invalid')

  async function once(input: unknown, outside: AbortSignal | undefined): Promise<O> {
    const current = mayAsk(id)
    outside?.throwIfAborted()
    const requestId = crypto.randomUUID()
    const deadline = AbortSignal.timeout(timeout)
    const signal = outside ? AbortSignal.any([outside, deadline]) : deadline
    try {
      const { revision } = current
      const answer = await send({ id, version, requestId, revision, input }, signal)
      if (answer.status === 0 || troubleOf(answer)) throw new ControllerError('unavailable')
      const result = read(answer)
      if (current !== session) throw new ControllerError(mode === 'W' ? 'unknown' : 'stale')
      if (
        field(result, 'version') !== version ||
        field(result, 'requestId') !== requestId ||
        !Object.hasOwn(result as object, 'value')
      )
        throw new ControllerError('invalid')
      return field(result, 'value') as O
    } catch (error) {
      if (
        error instanceof ControllerError &&
        ['sign-in', 'denied', 'stale', 'refused'].includes(error.code)
      ) {
        if (!['denied', 'refused'].includes(error.code) && current === session && !isApp())
          session = undefined
        throw error
      }
      if (!outside?.aborted) {
        const looked = look()
        // No automatic retries or failover after a possibly committed write.
        if (mode === 'R') await looked
      }
      if (mode === 'W') throw new ControllerError('unknown')
      outside?.throwIfAborted()
      if (linkNow().at === 'away') throw awayError()
      throw error instanceof ControllerError ? error : new ControllerError('unavailable')
    }
  }

  return async (...args) => {
    const { data, signal } = args[0] ?? {}
    mayAsk(id)
    if (linkNow().at === 'opening' || linkNow().at === 'away') {
      const kept = mode === 'R' ? await fromKept(id, data) : null
      if (kept) return kept.value as O
      await settled()
      if (linkNow().at === 'away') throw awayError()
    }
    try {
      return await once(data, signal)
    } catch (error) {
      if (!(error instanceof ControllerError)) throw error
      // Refused before it was read, by a server that changed: an app asks who
      // may do what again, and then once more.
      if (isApp() && (error.code === 'stale' || error.code === 'sign-in')) {
        await look()
        if (linkNow().at === 'away') throw awayError()
        return once(data, signal)
      }
      if (error.code !== 'away') throw error
      const kept = await fromKept(id, data)
      if (kept) return kept.value as O
      throw error
    }
  }
}
