import { feedGap } from '../../../lib/dashboard/feed-gap'
import type { VersionGap } from '../../../lib/dashboard/github'
import {
  type ImageFreshness,
  imageFreshness,
  imageTag,
  imageVersion,
  type RunningVersion,
} from '../../../lib/dashboard/images'
import { CLEANUP_DAYS } from './shared'

/* ── Cleanup ──────────────────────────────────────────────────────────── */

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
    schedules: { name: string; enabled: boolean }[]
  }
  /** The window the Loki counts are over. */
  days: number
}

export async function loadCleanup(): Promise<CleanupData> {
  // Cleanuparr's tag carries a real version and wins. Its image LABEL says
  // `24.04`, inherited from the Ubuntu base — the exact case that makes the
  // label a fallback rather than the primary. See lib/dashboard/images.ts.
  const cleanuparrVersion = await imageTag('cleanuparr')

  // The Loki counts (removed, blocked, searches, would-delete) and Janitorr's
  // announced schedules are the controller's to fill (`media.cleanup.loki`).
  const [janitorr, freshness] = await Promise.all([
    // Pinned to the channel `jvm-stable`, so the version comes off the image's
    // own OCI label. Not Janitorr's startup banner in Loki: that only exists
    // while the container restarted inside the 30-day retention window, and
    // the version silently became "unknown" past it.
    imageVersion('janitorr'),
    // And whether that channel has moved on from the pin — the label says
    // what the frozen artefact is, the registry says whether it is still what
    // `jvm-stable` serves.
    imageFreshness('janitorr'),
  ])

  // Both release gaps are the controller's feed reader's at `rust`
  // (`media.cleanup.feeds`, lib/dashboard/feed-gap.ts).
  const [cleanuparrGap, janitorrGap] = await Promise.all([
    feedGap('media.cleanup.feeds', 'Cleanuparr/Cleanuparr', cleanuparrVersion),
    feedGap('media.cleanup.feeds', 'Schaka/janitorr', janitorr.version),
  ])

  return {
    logState: 'pending' as const,
    cleanuparr: {
      version: cleanuparrVersion,
      gap: cleanuparrGap,
      removed: null,
      blocked: null,
      searches: null,
    },
    janitorr: { running: janitorr, gap: janitorrGap, freshness, wouldDelete: null, schedules: [] },
    days: CLEANUP_DAYS,
  }
}
