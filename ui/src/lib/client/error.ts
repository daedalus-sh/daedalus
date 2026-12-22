export class ControllerError extends Error {
  readonly code:
    | 'sign-in'
    | 'denied'
    | 'stale'
    | 'update'
    | 'unavailable'
    | 'unknown'
    | 'invalid'
    | 'refused'
  /** `reason` is the controller's own sentence, for `refused` alone. */
  constructor(code: ControllerError['code'], reason?: string) {
    super(
      reason ??
        {
          'sign-in': 'Sign in to continue.',
          denied: 'This account cannot perform that action.',
          stale: 'The controller has changed. Reload before continuing.',
          update: 'This box is older than this app. Update the box to use this.',
          unavailable: 'The controller is unavailable.',
          unknown: 'The outcome is unknown. Check the current state before trying again.',
          invalid: 'The controller returned an unexpected response.',
          refused: 'The controller refused this.',
        }[code],
    )
    this.code = code
  }
}
