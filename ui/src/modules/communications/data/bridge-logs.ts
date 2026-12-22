// Proton Mail Bridge's own warnings and errors over the last day, as the
// controller reads them from Loki (`communications.proton.loki`,
// agent/queries/src/loki/bridge.rs): lines grouped by level and message, the
// routine token-refresh 401s told apart from a revoked session.

export type LogLevel = 'warn' | 'error'

/** What a group of lines means for whoever reads it. */
export type LogVerdict = 'routine' | 'sign-in' | null

export type BridgeLogGroup = {
  level: LogLevel
  message: string
  /** The newest line's `error` field, when it carries one: usually the whole diagnosis. */
  detail: string | null
  count: number
  /** Milliseconds since the epoch, of the newest line. */
  lastAt: number
  verdict: LogVerdict
}

export type BridgeLogs = {
  /** How far back the lines go. */
  windowHours: number
  /** Lines in the window, routine ones apart. */
  warnings: number
  errors: number
  routine: number
  /** Newest first. */
  groups: BridgeLogGroup[]
  /** The window held more lines than one read returns: the counts are lower bounds. */
  capped: boolean
}
