import type { AppResources } from '../../../lib/apps/metrics'
import type { VersionGap } from '../../../lib/dashboard/github'

/** The bridge's own words for a login (bridgev2 status.BridgeStateEvent). */
export type LoginState =
  | 'CONNECTING'
  | 'BACKFILLING'
  | 'CONNECTED'
  | 'TRANSIENT_DISCONNECT'
  | 'BAD_CREDENTIALS'
  | 'UNKNOWN_ERROR'
  | 'LOGGED_OUT'
  | (string & {})

export type BridgeLogin = {
  id: string
  name: string
  phone: string
  state: LoginState
  /** A machine code, e.g. `wa-phone-offline`. Empty when none. */
  error: string
  /** The bridge's sentence for it. */
  message: string
  /** When the state began, unix seconds. Null: not said. */
  since: number | null
}

/** One bridge as the helper reports it. */
export type BridgeStatus = {
  ready: boolean
  bot: string
  commandPrefix: string
  logins: BridgeLogin[]
  error: string
}

export type MatrixStatus = {
  schema: 1
  generatedAt: string
  homeserver: {
    serverName: string
    healthy: boolean
    version: string
    error: string
  }
  operator: {
    mxid: string
    signedIn: boolean
    joinedRooms: number | null
    error: string
  }
  whatsapp: BridgeStatus
  /** Null: the box carries no LinkedIn bridge (or its helper predates it). */
  linkedin: BridgeStatus | null
}

export type MatrixReport = {
  status: MatrixStatus | null
  /** Written within REPORTING_MS. False: missing, unreadable or old — the helper is not running. */
  reporting: boolean
  error: string | null
}

export type MatrixData = {
  metricsState?:
    | 'pending'
    | {
        current: 'available' | 'disabled' | 'unavailable'
        history: 'available' | 'disabled' | 'unavailable'
      }
  metricsAsOf?: number
  report: MatrixReport
  synapse: {
    gap: VersionGap
    resources: AppResources
  }
  whatsapp: {
    gap: VersionGap
    resources: AppResources
  }
  linkedin: {
    gap: VersionGap
    resources: AppResources
  }
}
