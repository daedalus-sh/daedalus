import type { VersionGap } from '../../../lib/dashboard/github'
import type { RunningVersion } from '../../../lib/dashboard/images'
import { ownedGap, ownedImage } from './gap'

// The Probes tab: gatus, read through the controller — what is not answering
// now, the worst 7-day uptimes, the slowest endpoints, the soonest cert.

export type ProbesData = {
  metricsState?: 'pending' | 'available' | 'disabled' | 'unavailable'
  metricsAsOf?: number
  up: number | null
  down: number | null
  uptime24h: number | null
  /** Not answering right now, named. */
  failing: string[]
  /** Lowest 7-day uptime — ascending, because the bottom is the point. */
  worst: { name: string; uptime: number }[]
  slowest: { label: string; value: number }[]
  /** Soonest certificate expiry, and which hostname it belongs to. */
  cert: { days: number | null; host: string | null }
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

export async function loadProbes(): Promise<ProbesData> {
  const running = await ownedImage('monitoring.probes.version', 'gatus')
  // Every probe figure is the controller's to fill (`monitoring.probes.metrics`).
  return {
    metricsState: 'pending',
    running,
    gap: await ownedGap('monitoring.probes.version', 'gatus', running.version),
    up: null,
    down: null,
    uptime24h: null,
    failing: [],
    worst: [],
    slowest: [],
    cert: { days: null, host: null },
  }
}
