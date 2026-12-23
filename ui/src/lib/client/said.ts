// What an app's own side answers its page with, and how long the page waits.
import type { Answer } from './types.ts'

/** `body` is null when what came was not JSON; `host` is the box's name. */
export type Said = { status: number; body: string | null; host: string | null }

export function read({ status, body }: Said): Answer {
  if (body === null) return { status, body: undefined }
  try {
    return { status, body: JSON.parse(body) }
  } catch {
    return { status, body: undefined }
  }
}

/** `p`, given up when `signal` fires. The app's own side has its deadline too. */
export function until<T>(p: Promise<T>, signal: AbortSignal): Promise<T> {
  return new Promise((done, failed) => {
    const stop = () => failed(signal.reason)
    if (signal.aborted) stop()
    signal.addEventListener('abort', stop, { once: true })
    p.then(done, failed).finally(() => signal.removeEventListener('abort', stop))
  })
}
