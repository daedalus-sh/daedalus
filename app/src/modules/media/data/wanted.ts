import { pendingGap } from '../../../lib/dashboard/feed-gap'
import type { VersionGap } from '../../../lib/dashboard/github'
import { imageVersion, type RunningVersion } from '../../../lib/dashboard/images'
import { CLEANUP_DAYS } from './shared'

/* ── Sonarr and Radarr ────────────────────────────────────────────────── */

/**
 * One shape for both, because they ARE one program.
 *
 * Sonarr and Radarr are the same codebase pointed at different content: the
 * same v3 API, the same queue, the same health checks, the same history events.
 * Writing them as two loaders and two views would be two copies of one thing
 * that then drift, and the places where they genuinely differ — episodes have
 * an air date, movies have three release dates — are a field, not a file.
 */
export type ArrData = {
  app: 'sonarr' | 'radarr'
  version: string | null
  gap: VersionGap
  /** The service's OWN health checks. Nothing else on this box reports these. */
  health: { level: 'warn' | 'bad'; source: string; message: string; url: string | null }[]
  counts: {
    /** Series, or movies. */
    library: number | null
    monitored: number | null
    /** Missing and monitored — what it is still looking for. */
    wanted: number | null
    queued: number | null
    /** What the library occupies, as the *arr itself measures it. */
    sizeBytes: number | null
  }
  queue: {
    title: string
    status: string
    pct: number
    sizeBytes: number
    /** Set when the *arr flagged the item — a manual import, a failed unpack. */
    issue: string | null
  }[]
  /** Airing or releasing in the next fortnight, soonest first. */
  upcoming: { title: string; sub: string | null; date: string; inDays: number; have: boolean }[]
  /** What it has been doing, newest first. */
  history: {
    title: string
    event: string
    tone: 'ok' | 'warn' | 'bad' | 'muted'
    ageDays: number | null
  }[]
  /** Where the library lives, as the container sees it. */
  disk: { path: string; freeBytes: number; totalBytes: number }[]
}

/**
 * Sonarr or Radarr, as the controller reads them (`media.wanted.sonarr`,
 * `media.wanted.radarr`, the modules reader with each one's own key): it fills
 * every field this leaves at its failed-read value. 6.1.6 removed the app's
 * reads, and the two API keys left this container with them.
 */
export async function loadArr(app: 'sonarr' | 'radarr'): Promise<ArrData> {
  return {
    app,
    version: null,
    // The controller's feed reader fills it (`media.wanted.feeds`).
    gap: pendingGap(null),
    health: [],
    counts: { library: null, monitored: null, wanted: null, queued: null, sizeBytes: null },
    queue: [],
    upcoming: [],
    history: [],
    disk: [],
  }
}

/* ── Recyclarr ────────────────────────────────────────────────────────── */

/**
 * Recyclarr, which lives with Sonarr and Radarr rather than with the cleaners.
 *
 * It and the cleaners (Cleanuparr, Janitorr) are all timers nobody watches,
 * but that is the wrong axis: what
 * Recyclarr DOES is write custom formats and scoring into the two *arrs, so
 * its output is their configuration and the page you want it next to is
 * theirs. The cleaners act on the download queue and the library instead.
 */
export type RecyclarrData = {
  logState?: 'pending' | 'disabled' | 'available' | 'unavailable'
  logAsOf?: number
  /**
   * From the image label.
   *
   * Recyclarr is pinned to a bare major (`:8`) — a channel — prints no banner,
   * exposes no API and logs no version; the image's
   * `org.opencontainers.image.version` is the one place the running version
   * is written down.
   */
  running: RunningVersion
  gap: VersionGap
  /** How its last scheduled run ended, and when. */
  lastRun: { ok: boolean; day: string } | null
  errors: number | null
  /**
   * What the last sync actually changed, per *arr instance.
   *
   * The number that makes this service legible: "updated 2, skipped 59" is the
   * difference between a job that ran and a job that did something — including
   * the something that silently reverted a profile somebody edited by hand.
   */
  synced: { instance: string; updated: number; skipped: number }[]
  /** The window `errors` is counted over. */
  days: number
}

export async function loadRecyclarr(): Promise<RecyclarrData> {
  // Recyclarr has no API, no metrics and no UI: how the last sync ended, its
  // errors and what it changed come from its log, which the controller reads
  // (`media.wanted.loki`). See `RecyclarrData.running` for the version.
  const running = await imageVersion('recyclarr')

  return {
    running,
    // The controller's feed reader fills it (`media.wanted.feeds`).
    gap: pendingGap(running.version),
    logState: 'pending' as const,
    lastRun: null,
    errors: null,
    synced: [],
    days: CLEANUP_DAYS,
  }
}
