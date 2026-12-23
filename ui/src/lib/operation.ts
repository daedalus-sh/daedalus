// The page's side of an action: `operation` is what every function in
// server/ is, and the controller answers it (agent/src/service/web/operations.rs),
// asked through this page's client (client/types.ts).
//
// Bootstrap permissions inform the UI only. The receiver must authorize each
// operation again.
import { ControllerError } from './client/error.ts'
import { client } from './client/index.ts'
import type { Answer } from './client/types.ts'

export { ControllerError } from './client/error.ts'

const version = 1
const timeout = 15_000
type Mode = 'R' | 'W'
type Session = {
  revision: string
  allowed: ReadonlySet<string>
  /** Everything this box has, said to an app: its screens may be newer. */
  offers: ReadonlySet<string> | null
}
let session: Session | undefined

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

export async function bootstrap(within = timeout) {
  session = undefined
  const info = read(await client.bootstrap(AbortSignal.timeout(within)))
  if (field(info, 'signedIn') === false && !location.pathname.startsWith('/access'))
    throw new ControllerError('sign-in')
  if (field(info, 'version') !== version) throw new ControllerError('stale')
  const revision = field(info, 'revision')
  const allowed = names(field(info, 'allowed'))
  if (typeof revision !== 'string' || !revision || !allowed) throw new ControllerError('invalid')
  session = { revision, allowed, offers: names(field(info, 'offers')) }
}

type Options<I> = { signal?: AbortSignal } & ([I] extends [undefined]
  ? { data?: undefined }
  : { data: I })

/** One action, as a page calls it. */
type Operation<I, O> = (
  ...args: [I] extends [undefined] ? [options?: Options<I>] : [options: Options<I>]
) => Promise<O>

export function operation<I, O>(id: string, mode: Mode): Operation<I, O> {
  if (!/^[a-z][a-z0-9_.]*$/.test(id)) throw new ControllerError('invalid')
  return async (...args) => {
    const options = args[0] ?? {}
    const current = session
    if (!current) throw new ControllerError('stale')
    if (current.offers && !current.offers.has(id)) throw new ControllerError('update')
    if (!current.allowed.has(id)) throw new ControllerError('denied')
    options.signal?.throwIfAborted()
    const requestId = crypto.randomUUID()
    const deadline = AbortSignal.timeout(timeout)
    const signal = options.signal ? AbortSignal.any([options.signal, deadline]) : deadline
    try {
      const { revision } = current
      const result = read(
        await client.ask({ id, version, requestId, revision, input: options.data }, signal),
      )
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
        if (!['denied', 'refused'].includes(error.code) && current === session) session = undefined
        throw error
      }
      // No automatic retries or failover after a possibly committed write.
      if (mode === 'W') throw new ControllerError('unknown')
      options.signal?.throwIfAborted()
      throw error instanceof ControllerError ? error : new ControllerError('unavailable')
    }
  }
}
