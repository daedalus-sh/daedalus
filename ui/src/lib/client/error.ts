import type { Trouble } from './types.ts'

/** What stands between this device and the server, each its own sentence. */
export const TROUBLE: Record<Trouble, string> = {
  offline: 'This device is offline.',
  tunnel: 'Your home cannot be reached from here.',
  server: 'The server does not answer.',
  removed: 'This device was removed from the server.',
}

export class ControllerError extends Error {
  readonly code:
    | 'sign-in'
    | 'denied'
    | 'stale'
    | 'update'
    | 'away'
    | 'unavailable'
    | 'unknown'
    | 'invalid'
    | 'refused'
  /** `reason` is the server's own sentence, for `refused` alone. */
  constructor(code: ControllerError['code'], reason?: string, trouble?: Trouble) {
    super(
      reason ??
        {
          'sign-in': 'Sign in to continue.',
          denied: 'This account cannot perform that action.',
          stale: 'The server has changed. Reload before continuing.',
          update: 'Update the server to use this: it is older than this app.',
          away: TROUBLE[trouble ?? 'server'],
          unavailable: 'The server did not answer this.',
          unknown: 'It is not known whether this was done. Check before trying again.',
          invalid: 'The server returned an unexpected response.',
          refused: 'The server refused this.',
        }[code],
    )
    this.code = code
  }
}

/** A read or a change the server is not there for. It is nobody's failure. */
export const isAway = (e: unknown): boolean => e instanceof ControllerError && e.code === 'away'
