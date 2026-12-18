import { controllerInput } from '../../../core/bridge'
import type { Ctx } from '../../../core/ctx'
import { feedGap } from '../../../lib/dashboard/feed-gap'
import type { VersionGap } from '../../../lib/dashboard/github'
import { getJson } from '../../../lib/http'
import { ARR_TAG } from './shared'
import type { ArrData } from './wanted'

/* ── Prowlarr ─────────────────────────────────────────────────────────── */

export type ProwlarrData = {
  version: string | null
  gap: VersionGap
  health: ArrData['health']
  counts: { enabled: number | null; disabled: number | null }
  /** Busiest first. */
  indexers: {
    name: string
    enabled: boolean
    protocol: string
    queries: number
    grabs: number
    failedQueries: number
    failedGrabs: number
    /** Milliseconds. Null when it has never been asked. */
    responseMs: number | null
  }[]
}

export async function loadProwlarr(ctx: Ctx): Promise<ProwlarrData> {
  const base = `${ctx.hosts.service('prowlarr')}/api/v1`
  const auth = { headers: { 'X-Api-Key': ctx.secret('PROWLARR_API_KEY') } }
  // The controller reads it when it names 'media.indexer.prowlarr': then every read here is a
  // failed one, and it fills those fields (all but the release gap).
  const get: typeof getJson = controllerInput('media.indexer.prowlarr') ? async () => null : getJson

  const [status, health, stats, indexers] = await Promise.all([
    get<{ version?: string }>(`${base}/system/status`, auth),
    get<{ type?: string; source?: string; message?: string; wikiUrl?: string }[]>(
      `${base}/health`,
      auth,
    ),
    get<{
      indexers?: {
        indexerName?: string
        numberOfQueries?: number
        numberOfGrabs?: number
        numberOfFailedQueries?: number
        numberOfFailedGrabs?: number
        averageResponseTime?: number
      }[]
    }>(`${base}/indexerstats`, auth),
    get<{ name?: string; enable?: boolean; protocol?: string }[]>(`${base}/indexer`, auth),
  ])

  const version = status?.version ?? null
  const byName = new Map((indexers ?? []).map((i) => [i.name ?? '', i]))

  return {
    version,
    // The release gap is the controller's feed reader's at `rust`
    // (`media.indexer.feeds`, lib/dashboard/feed-gap.ts).
    gap: await feedGap('media.indexer.feeds', 'Prowlarr/Prowlarr', version, { tag: ARR_TAG }),
    health: (health ?? [])
      .filter((h) => h.type === 'warning' || h.type === 'error')
      .map((h) => ({
        level: h.type === 'error' ? ('bad' as const) : ('warn' as const),
        source: (h.source ?? '').replace(/Check$/, ''),
        message: h.message ?? '',
        url: h.wikiUrl ?? null,
      })),
    counts: {
      enabled: indexers === null ? null : indexers.filter((i) => i.enable === true).length,
      disabled: indexers === null ? null : indexers.filter((i) => i.enable !== true).length,
    },
    indexers: (stats?.indexers ?? [])
      .map((s) => {
        const name = s.indexerName ?? '?'
        const meta = byName.get(name)
        return {
          name,
          // An indexer with stats and no entry in the list has been deleted
          // since those queries were counted; it is not enabled.
          enabled: meta?.enable === true,
          protocol: meta?.protocol ?? 'unknown',
          queries: s.numberOfQueries ?? 0,
          grabs: s.numberOfGrabs ?? 0,
          failedQueries: s.numberOfFailedQueries ?? 0,
          failedGrabs: s.numberOfFailedGrabs ?? 0,
          responseMs: s.averageResponseTime ?? null,
        }
      })
      .sort((a, b) => b.queries - a.queries),
  }
}
