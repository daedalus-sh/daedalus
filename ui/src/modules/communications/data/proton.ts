import type { AppResources } from '../../../lib/apps/metrics'
import type { VersionGap } from '../../../lib/dashboard/github'
import type { BridgeReport } from './bridge'
import type { BridgeLogs } from './bridge-logs'

export type ProtonData = {
  metricsState?:
    | 'pending'
    | {
        current: 'available' | 'disabled' | 'unavailable'
        history: 'available' | 'disabled' | 'unavailable'
      }
  metricsAsOf?: number
  report: BridgeReport
  gap: VersionGap
  /** Where `gap.installed` came from: Bridge itself while it reports, else the build set here. */
  versionFrom: 'bridge' | 'pin'
  resources: AppResources
  /** The last day of Bridge's warnings and errors. Null: Loki did not answer. */
  logState?: 'pending' | 'available' | 'unavailable' | 'disabled'
  logAsOf?: number
  logs: BridgeLogs | null
}
