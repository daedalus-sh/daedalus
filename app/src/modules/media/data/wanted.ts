import { controllerInput } from '../../../core/bridge'
import type { Ctx } from '../../../core/ctx'
import { feedGap } from '../../../lib/dashboard/feed-gap'
import type { VersionGap } from '../../../lib/dashboard/github'
import { imageVersion, type RunningVersion } from '../../../lib/dashboard/images'
import { localDay } from '../../../lib/format'
import { getJson } from '../../../lib/http'
import { ARR_TAG, CLEANUP_DAYS, daysSince } from './shared'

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

const ARRS = {
  sonarr: {
    keyName: 'SONARR_API_KEY',
    repo: 'Sonarr/Sonarr',
    /** The collection endpoint, which is also what "library" counts. */
    items: 'series',
  },
  radarr: {
    keyName: 'RADARR_API_KEY',
    repo: 'Radarr/Radarr',
    items: 'movie',
  },
} as const

/** How far ahead the calendar looks. Two weeks is a fortnight of evenings. */
const CALENDAR_DAYS = 14

// Sonarr's, Radarr's and Recyclarr's release gaps are the controller's feed
// reader's at `rust` (`media.wanted.feeds`, lib/dashboard/feed-gap.ts).
const FEEDS = 'media.wanted.feeds'

export async function loadArr(app: 'sonarr' | 'radarr', ctx: Ctx): Promise<ArrData> {
  const cfg = ARRS[app]
  const base = `${ctx.hosts.service(app)}/api/v3`
  const auth = { headers: { 'X-Api-Key': ctx.secret(cfg.keyName) } }
  const now = Date.now()
  const day = 86_400_000
  // The controller reads it when it names `media.wanted.${app}`: then every read here is a
  // failed one, and it fills those fields (all but the release gap).
  const get: typeof getJson = controllerInput(`media.wanted.${app}`) ? async () => null : getJson

  const [status, health, items, wanted, queue, calendar, history, disk] = await Promise.all([
    get<{ version?: string }>(`${base}/system/status`, auth),
    get<{ type?: string; source?: string; message?: string; wikiUrl?: string }[]>(
      `${base}/health`,
      auth,
    ),
    get<{ monitored?: boolean; statistics?: { sizeOnDisk?: number } }[]>(
      `${base}/${cfg.items}`,
      auth,
    ),
    get<{ totalRecords?: number }>(`${base}/wanted/missing?pageSize=1`, auth),
    get<{
      totalRecords?: number
      records?: {
        title?: string
        status?: string
        size?: number
        sizeleft?: number
        trackedDownloadStatus?: string
        statusMessages?: { title?: string }[]
        errorMessage?: string
      }[]
    }>(`${base}/queue?pageSize=20&includeEpisode=true&includeSeries=true&includeMovie=true`, auth),
    get<
      {
        title?: string
        seriesTitle?: string
        series?: { title?: string }
        seasonNumber?: number
        episodeNumber?: number
        airDateUtc?: string
        inCinemas?: string
        digitalRelease?: string
        physicalRelease?: string
        hasFile?: boolean
        episodeFileId?: number
      }[]
    >(
      // The window is the box's days, not UTC's: a bare UTC date past 21:00
      // here is already tomorrow, and the evening's own airings then drop out
      // of "what is coming" at exactly the hour someone is looking at it.
      `${base}/calendar?start=${localDay(now)}&end=${localDay(now + CALENDAR_DAYS * day)}&includeSeries=true`,
      auth,
    ),
    get<{
      records?: {
        eventType?: string
        date?: string
        sourceTitle?: string
        episode?: { title?: string }
        movie?: { title?: string }
        series?: { title?: string }
      }[]
    }>(`${base}/history?pageSize=12&sortKey=date&sortDirection=descending`, auth),
    get<{ path?: string; freeSpace?: number; totalSpace?: number }[]>(`${base}/diskspace`, auth),
  ])

  const version = status?.version ?? null
  const library = items ?? null

  return {
    app,
    version,
    gap: await feedGap(FEEDS, cfg.repo, version, { tag: ARR_TAG }),
    health: (health ?? [])
      // `notice` is the level the *arrs use for "this is how it is configured",
      // which is not a fault and would sit permanently on the panel.
      .filter((h) => h.type === 'warning' || h.type === 'error')
      .map((h) => ({
        level: h.type === 'error' ? ('bad' as const) : ('warn' as const),
        source: (h.source ?? '').replace(/Check$/, ''),
        message: h.message ?? '',
        url: h.wikiUrl ?? null,
      })),
    counts: {
      library: library?.length ?? null,
      monitored: library === null ? null : library.filter((i) => i.monitored === true).length,
      wanted: wanted?.totalRecords ?? null,
      queued: queue?.totalRecords ?? null,
      sizeBytes:
        library === null ? null : library.reduce((n, i) => n + (i.statistics?.sizeOnDisk ?? 0), 0),
    },
    queue: (queue?.records ?? []).map((r) => {
      const size = r.size ?? 0
      const left = r.sizeleft ?? 0
      return {
        title: r.title ?? '?',
        status: r.status ?? 'unknown',
        pct: size > 0 ? ((size - left) / size) * 100 : 0,
        sizeBytes: size,
        // The one field on this endpoint nothing else reports: an item sitting
        // at 100% that will never import, because it needs a hand.
        issue:
          r.errorMessage ??
          r.statusMessages?.[0]?.title ??
          (r.trackedDownloadStatus === 'warning' || r.trackedDownloadStatus === 'error'
            ? r.trackedDownloadStatus
            : null),
      }
    }),
    upcoming: (calendar ?? [])
      .map((c) => {
        // Sonarr answers with an air date; Radarr with up to three release
        // dates, of which the earliest that exists is the one worth showing —
        // a cinema date is when it becomes findable at all.
        const when =
          c.airDateUtc ??
          [c.digitalRelease, c.physicalRelease, c.inCinemas]
            .filter((d): d is string => d !== undefined)
            .sort()[0] ??
          null
        if (when === null) return null
        const stamp = Date.parse(when)
        const episode =
          c.seasonNumber === undefined || c.episodeNumber === undefined
            ? null
            : `S${String(c.seasonNumber).padStart(2, '0')}E${String(c.episodeNumber).padStart(2, '0')}`
        return {
          title: c.series?.title ?? c.seriesTitle ?? c.title ?? '?',
          sub: episode === null ? null : `${episode} · ${c.title ?? ''}`.trim(),
          date: when.slice(0, 10),
          inDays: Math.round((stamp - now) / day),
          have: c.hasFile === true || (c.episodeFileId ?? 0) > 0,
        }
      })
      .filter((c): c is NonNullable<typeof c> => c !== null)
      .sort((a, b) => a.inDays - b.inDays)
      .slice(0, 12),
    history: (history?.records ?? []).map((r) => {
      const kind = r.eventType ?? ''
      return {
        title: r.series?.title ?? r.movie?.title ?? r.episode?.title ?? r.sourceTitle ?? '?',
        // An unmapped event type is shown as itself rather than as "unknown":
        // the *arrs add new ones, and the raw name is always more informative
        // than a placeholder that hides which one it was.
        ...(EVENTS[kind] ?? { event: kind === '' ? 'unknown' : kind, tone: 'muted' as const }),
        ageDays: daysSince(r.date, now),
      }
    }),
    disk: (disk ?? [])
      // `/config` and `/` are the container's own filesystem, which is the box's
      // root disk under a different name — the library is the only one that
      // says anything here.
      .filter((d) => d.path === '/data' || d.path === '/s2/tv')
      .map((d) => ({
        path: d.path ?? '?',
        freeBytes: d.freeSpace ?? 0,
        totalBytes: d.totalSpace ?? 0,
      })),
  }
}

/**
 * History event types, as words and a tone.
 *
 * Only `downloadFailed` and `importFailed` are coloured. A grab and an import
 * are the machine working, and colouring them makes the two events that mean
 * somebody has to look invisible in a wall of green.
 */
const EVENTS: Record<string, { event: string; tone: 'ok' | 'warn' | 'bad' | 'muted' }> = {
  grabbed: { event: 'grabbed', tone: 'muted' },
  downloadFolderImported: { event: 'imported', tone: 'muted' },
  downloadFailed: { event: 'download failed', tone: 'bad' },
  importFailed: { event: 'import failed', tone: 'bad' },
  episodeFileDeleted: { event: 'file deleted', tone: 'warn' },
  movieFileDeleted: { event: 'file deleted', tone: 'warn' },
  episodeFileRenamed: { event: 'renamed', tone: 'muted' },
  movieFileRenamed: { event: 'renamed', tone: 'muted' },
  movieFolderImported: { event: 'imported', tone: 'muted' },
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
    gap: await feedGap(FEEDS, 'recyclarr/recyclarr', running.version, { notesWhenUnknown: true }),
    logState: 'pending' as const,
    lastRun: null,
    errors: null,
    synced: [],
    days: CLEANUP_DAYS,
  }
}
