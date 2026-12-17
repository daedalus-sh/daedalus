import { controllerInput } from '../../../core/bridge'
import type { Ctx } from '../../../core/ctx'
import type { VersionGap } from '../../../lib/dashboard/github'
import { getJson } from '../../../lib/http'
import { ownedGap } from './gap'

// The Metrics tab: prometheus about itself — its targets (and why the dead
// ones are dead), the TSDB's size and reach, and the binary's own version.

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
  down: { job: string; instance: string; error: string }[]
  series: number | null
  samplesPerSec: number | null
  storageBytes: number | null
  seriesTrend: number[]
  slowestScrapes: { label: string; value: number }[]
  /** How much of the retention window is actually in the TSDB. */
  retention: { days: number | null; oldestDays: number | null }
  /** What the running binary says it is, from `/api/v1/status/buildinfo`. */
  version: string | null
  gap: VersionGap
}

export async function loadMetrics(ctx: Ctx): Promise<MetricsData> {
  const mode = ctx.prom.controllerMetric
  // The controller fills the three target fields after this answer.
  const controllerTargets = mode === 'monitor-targets' || mode === 'monitor-metrics-targets'
  // The TSDB figures (series, samples, storage, retention, the trend and the
  // slowest scrapes) are the controller's to fill (`monitoring.metrics.tsdb`).
  const [targets, build] = await Promise.all([
    controllerTargets ? { up: null, down: null, list: [] } : loadTargets(ctx),
    // The HTTP API again: the binary's own version is not a metric.
    controllerInput('monitoring.metrics.version')
      ? null
      : getJson<{ data?: { version?: string } }>(`${ctx.prom.url()}/api/v1/status/buildinfo`),
  ])

  const version = build?.data?.version ?? null

  return {
    metricsState: 'pending' as const,
    ...(controllerTargets ? { targetsState: 'pending' as const } : {}),
    version,
    // No sameMajor. Prometheus also maintains an LTS line — v3.5.x releases
    // land between the 3.13.x ones — but both are major 3, so the filter would
    // not touch them; what keeps them out is that they sort BELOW what is
    // running and so are simply not "behind".
    gap: await ownedGap('monitoring.metrics.version', 'prometheus', version),
    targetsUp: targets.up,
    targetsDown: targets.down,
    down: targets.list,
    series: null,
    samplesPerSec: null,
    storageBytes: null,
    seriesTrend: [],
    slowestScrapes: [],
    retention: { days: null, oldestDays: null },
  }
}

/**
 * Scrape targets, from prometheus's own API rather than from `up`.
 *
 * `up == 0` says a target failed; only the API carries `lastError`, which is
 * the difference between "prometheus cannot reach immich" and "immich answered
 * 401". Both read as a dead target on the graph.
 */
async function loadTargets(ctx: Ctx): Promise<{
  up: number | null
  down: number | null
  list: { job: string; instance: string; error: string }[]
}> {
  const body = await getJson<{
    data?: {
      activeTargets?: {
        health: string
        lastError?: string
        labels?: Record<string, string>
        scrapePool?: string
      }[]
    }
  }>(`${ctx.prom.url()}/api/v1/targets?state=any`)

  const targets = body?.data?.activeTargets
  if (targets === undefined) return { up: null, down: null, list: [] }

  const down = targets.filter((t) => t.health !== 'up')
  return {
    up: targets.length - down.length,
    down: down.length,
    list: down.map((t) => ({
      job: t.labels?.job ?? t.scrapePool ?? '?',
      instance: t.labels?.instance ?? '?',
      error: t.lastError !== undefined && t.lastError !== '' ? t.lastError : 'no error reported',
    })),
  }
}
