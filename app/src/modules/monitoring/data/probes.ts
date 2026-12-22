import type { VersionGap } from '../../../lib/dashboard/github'
import type { RunningVersion } from '../../../lib/dashboard/images'

export type ProbesData = {
  metricsState?: 'pending' | 'available' | 'disabled' | 'unavailable'
  metricsAsOf?: number
  up: number | null
  down: number | null
  uptime24h: number | null
  /** Not answering right now, named. */
  failing: string[]
  /** Lowest 7-day uptime — ascending, because the bottom is the point. */
  worst: {
    name: string
    uptime: number
  }[]
  slowest: {
    label: string
    value: number
  }[]
  /** Soonest certificate expiry, and which hostname it belongs to. */
  cert: {
    days: number | null
    host: string | null
  }
  /**
   * From the image, because gatus serves no version anywhere.
   *
   * `/api/v1/config` is the only unauthenticated endpoint it publishes and it
   * answers with three booleans about the login form. So the pin is the whole
   * answer here, and the page says so rather than presenting it as a reading.
   */
  running: RunningVersion
  gap: VersionGap
}
