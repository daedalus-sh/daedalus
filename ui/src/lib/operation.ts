// The browser's side of an action: `operation` is what every function in
// server/ is, and the controller answers it (agent/src/service/web/operations.rs).
//
// The session cookie never enters JavaScript. Bootstrap permissions inform
// the UI only. The receiver must authorize each operation again.
import { readCapped } from './read-capped.ts'

const version = 1
const timeout = 15_000
type Mode = 'R' | 'W'
type Session = { revision: string; allowed: ReadonlySet<string> }
let session: Session | undefined
export class ControllerError extends Error {
  readonly code: 'sign-in' | 'denied' | 'stale' | 'unavailable' | 'unknown' | 'invalid' | 'refused'
  /** `reason` is the controller's own sentence, for `refused` alone. */
  constructor(code: ControllerError['code'], reason?: string) {
    super(
      reason ??
        {
          'sign-in': 'Sign in to continue.',
          denied: 'This account cannot perform that action.',
          stale: 'The controller has changed. Reload before continuing.',
          unavailable: 'The controller is unavailable.',
          unknown: 'The outcome is unknown. Check the current state before trying again.',
          invalid: 'The controller returned an unexpected response.',
          refused: 'The controller refused this.',
        }[code],
    )
    this.code = code
  }
}
// A failed operation says why in one fixed sentence (operations.rs `OpError`),
// so a write it answered is not a write whose outcome is unknown.
async function told(response: Response): Promise<ControllerError | undefined> {
  if (response.headers.get('content-type')?.split(';')[0] !== 'application/json') return undefined
  const bytes = await readCapped(response.body, 1024)
  if (!bytes) return undefined
  try {
    const { error } = JSON.parse(new TextDecoder().decode(bytes))
    if (typeof error === 'string' && error !== '') return new ControllerError('refused', error)
  } catch {
    // Not ours: the status alone speaks.
  }
  return undefined
}
async function check(response: Response) {
  if (response.status === 401) throw new ControllerError('sign-in')
  if (response.status === 403) throw new ControllerError('denied')
  if (response.status === 412 || response.status === 426) throw new ControllerError('stale')
  if (!response.ok) throw (await told(response)) ?? new ControllerError('unavailable')
  if (response.headers.get('content-type')?.split(';')[0] !== 'application/json')
    throw new ControllerError('invalid')
}
async function json(response: Response, limit: number) {
  await check(response)
  const bytes = await readCapped(response.body, limit)
  if (!bytes) throw new ControllerError('invalid')
  return JSON.parse(new TextDecoder('utf-8', { fatal: true }).decode(bytes))
}
const defaults = {
  credentials: 'same-origin',
  mode: 'same-origin',
  cache: 'no-store',
  redirect: 'error',
} as const
export async function bootstrap() {
  session = undefined
  const response = await fetch('/operations/bootstrap', {
    ...defaults,
    signal: AbortSignal.timeout(timeout),
  })
  const info = await json(response, 64 * 1024)
  if (info?.signedIn === false && !location.pathname.startsWith('/access'))
    throw new ControllerError('sign-in')
  if (info?.version !== version) throw new ControllerError('stale')
  if (
    typeof info.revision !== 'string' ||
    !info.revision ||
    !Array.isArray(info.allowed) ||
    !info.allowed.every((k: unknown) => typeof k === 'string')
  )
    throw new ControllerError('invalid')
  if (typeof document !== 'undefined')
    document.documentElement.toggleAttribute(
      'data-log-viewer',
      response.headers.get('x-log-viewer') === '1',
    )
  session = { revision: info.revision, allowed: new Set<string>(info.allowed) }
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
    if (!current.allowed.has(id)) throw new ControllerError('denied')
    options.signal?.throwIfAborted()
    const requestId = crypto.randomUUID()
    const deadline = AbortSignal.timeout(timeout)
    const signal = options.signal ? AbortSignal.any([options.signal, deadline]) : deadline
    const body = JSON.stringify({
      id,
      version,
      requestId,
      revision: current.revision,
      input: options.data,
    })
    try {
      const response = await fetch('/operations/' + id, {
        ...defaults,
        method: 'POST',
        signal,
        headers: { 'Content-Type': 'application/json' },
        body,
      })
      const result = await json(response, 8 * 1024 * 1024)
      if (current !== session) throw new ControllerError(mode === 'W' ? 'unknown' : 'stale')
      if (
        result?.version !== version ||
        result.requestId !== requestId ||
        !Object.hasOwn(result, 'value')
      )
        throw new ControllerError('invalid')
      return result.value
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
