import type { VersionGap } from '../../../lib/dashboard/github'
import type { ImageFreshness, RunningVersion } from '../../../lib/dashboard/images'

/**
 * The two services that act ON the library rather than filling it.
 *
 * They share a tab because they share a failure mode: both do their work on a
 * timer, neither has a UI you would open unprompted, and the only evidence
 * either is alive is a log line. Neither publishes the numbers this tab shows,
 * so they are counted out of Loki — which is why the panel says so.
 */
export type CleanupData = {
  logState?: 'pending' | 'disabled' | 'available' | 'unavailable'
  logAsOf?: number
  cleanuparr: {
    version: string | null
    gap: VersionGap
    removed: number | null
    blocked: number | null
    searches: number | null
  }
  janitorr: {
    /** From the image label — its pin is the channel `jvm-stable`. */
    running: RunningVersion
    gap: VersionGap
    /** Whether the digest pin still matches the moving `jvm-stable` tag. */
    freshness: ImageFreshness | null
    /** Dry-run: what it WOULD have deleted in the window. */
    wouldDelete: number | null
    /**
     * The cleanups that report their own state, and whether each is armed.
     *
     * Not every cleanup Janitorr has — see `janitorrSchedules` — because only
     * some of them say so, and a list presented as complete would be a claim
     * this box cannot support.
     */
    schedules: {
      name: string
      enabled: boolean
    }[]
  }
  /** The window the Loki counts are over. */
  days: number
}
