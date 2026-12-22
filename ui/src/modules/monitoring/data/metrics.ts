import type { VersionGap } from '../../../lib/dashboard/github'

export type MetricsData = {
  metricsState?:
    | 'pending'
    | {
        current: 'available' | 'disabled' | 'unavailable'
        history: 'available' | 'disabled' | 'unavailable'
      }
  metricsAsOf?: number
  /** Set when the controller reads the targets (`monitoring.metrics.targets`). */
  targetsState?: 'pending' | 'disabled' | 'available' | 'unavailable'
  targetsUp: number | null
  targetsDown: number | null
  /** The targets that are not answering, with whatever they said about it. */
  down: {
    job: string
    instance: string
    error: string
  }[]
  series: number | null
  samplesPerSec: number | null
  storageBytes: number | null
  seriesTrend: number[]
  slowestScrapes: {
    label: string
    value: number
  }[]
  /** How much of the retention window is actually in the TSDB. */
  retention: {
    days: number | null
    oldestDays: number | null
  }
  /** What the running binary says it is, from `/api/v1/status/buildinfo`. */
  version: string | null
  gap: VersionGap
}
