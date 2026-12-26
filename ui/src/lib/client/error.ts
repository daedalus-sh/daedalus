import type { Trouble } from './types.ts'

/** What stands between this device and the server, each its own sentence. */
export const TROUBLE: Record<Trouble, string> = {
  offline: 'You are offline.',
  tunnel: 'Your home cannot be reached from here.',
  wifi: 'Your home answers on its own Wi-Fi alone.',
  server: 'Your home does not answer.',
  removed: 'This phone or computer was removed from your home.',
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
          stale: 'Your home has changed. Reload before continuing.',
          update: 'Update your home to use this: it is older than this app.',
          away: TROUBLE[trouble ?? 'server'],
          unavailable: 'Your home did not answer this.',
          unknown: 'It is not known whether this was done. Check before trying again.',
          invalid: 'Your home returned an unexpected response.',
          refused: 'Your home refused this.',
        }[code],
    )
    this.code = code
  }
}

/** A read or a change the server is not there for. It is nobody's failure. */
export const isAway = (e: unknown): boolean => e instanceof ControllerError && e.code === 'away'
