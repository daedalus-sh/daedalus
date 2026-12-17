import type { Ctx } from '../../core/ctx'

// The apps' status from Prometheus, for the list, the detail frame, the MCP
// tools and the phone, through the `Ctx` the caller hands in; and the shapes
// of the app tabs' readings, which the controller fills (`app.*.metrics`).

/** What these readers use of the Ctx. */
type Reads = Pick<Ctx, 'prom'>

export type AppStatus = {
  /** "running" | "attention" | "stopped" | "unknown" */
  state: 'running' | 'attention' | 'stopped' | 'unknown'
  /** container_up textfile metric: is the container process alive? */
  containerUp: boolean | null
  /** gatus probing the app's healthPath through traefik: is it actually serving? */
  healthy: boolean | null
  /** Requests per minute through traefik, 5m average. */
  rpm: number | null
  /** Sparkline of the same, one point per step. */
  spark: number[]
}

const EMPTY: AppStatus = {
  state: 'unknown',
  containerUp: null,
  healthy: null,
  rpm: null,
  spark: [],
}

/**
 * Status for every app in one round trip per metric, rather than per app, so
 * the list page's cost does not grow with the registry.
 *
 * State is deliberately two signals, not one. `container_up` says the process
 * exists; gatus says it answers. An app that is up but failing its health
 * probe is the interesting case ("needs attention") and a single boolean
 * would hide it.
 */
export async function appStatuses(ctx: Reads, names: string[]): Promise<Record<string, AppStatus>> {
  const out: Record<string, AppStatus> = Object.fromEntries(names.map((n) => [n, { ...EMPTY }]))
  if (names.length === 0) return out

  const alt = names.map((n) => ctx.prom.escape(n)).join('|')

  const [up, health, rpm, spark] = await Promise.all([
    ctx.prom.vector(`container_up{name=~"app-(${alt})"}`),
    ctx.prom.vector(`gatus_results_endpoint_success{key=~"web-apps_(${alt})"}`),
    ctx.prom.vector(
      `sum by (service) (rate(traefik_service_requests_total{service=~"(${alt})-svc@file"}[5m])) * 60`,
    ),
    ctx.prom.matrix(
      `sum by (service) (rate(traefik_service_requests_total{service=~"(${alt})-svc@file"}[5m])) * 60`,
      60,
      120,
    ),
  ])

  for (const r of up) {
    const n = (r.metric.name ?? '').replace(/^app-/, '')
    if (out[n]) out[n].containerUp = r.value[1] === '1'
  }
  for (const r of health) {
    const n = (r.metric.key ?? '').replace(/^web-apps_/, '')
    if (out[n]) out[n].healthy = r.value[1] === '1'
  }
  for (const r of rpm) {
    const n = serviceToName(r.metric.service)
    if (out[n]) out[n].rpm = Number(r.value[1])
  }
  for (const r of spark) {
    const n = serviceToName(r.metric.service)
    if (out[n]) out[n].spark = r.values.map(([, v]) => Number(v))
  }

  for (const n of names) {
    const s = out[n]
    if (!s) continue
    s.state =
      s.containerUp === null
        ? 'unknown'
        : !s.containerUp
          ? 'stopped'
          : s.healthy === false
            ? 'attention'
            : 'running'
  }

  return out
}

/** One resource dimension: what is being used, what it is allowed, history. */
type ResourceGauge = {
  used: number | null
  /** The LIVE cgroup limit, not the declared one. null = uncapped. */
  limit: number | null
  spark: number[]
}

export type AppResources = {
  cpu: ResourceGauge
  memory: ResourceGauge
  pids: ResourceGauge
  /** Cumulative OOM kills. Non-zero means the memory cap is actually biting. */
  oomKills: number | null
}

const NO_GAUGE: ResourceGauge = { used: null, limit: null, spark: [] }

export const NO_RESOURCES: AppResources = {
  cpu: NO_GAUGE,
  memory: NO_GAUGE,
  pids: NO_GAUGE,
  oomKills: null,
}

/**
 * One app's database on the shared cluster.
 *
 * Everything comes from postgres_exporter (`app-db-exporter`), which is the
 * only way in: each app's role can reach its own database and nothing else, so
 * daedalus — which holds credentials for `daedalus` alone — cannot connect to
 * another app's database to ask. The exporter connects as the cluster's
 * `monitoring` role and publishes per-database counters for all of them,
 * which is the whole reason it exists.
 *
 * The consequence is that this page can show shape and traffic but never
 * schema: no table list, no row counts, no slow queries. Those need a
 * connection, and giving daedalus one to every app's data would trade a real
 * boundary for a nicer panel.
 */
export type AppDatabase = {
  sizeBytes: number | null
  /** 30 days at a 12-hour step — growth is a slow signal. */
  sizeTrend: number[]
  connections: number | null
  /** Cluster-wide ceiling, shared by every app. */
  maxConnections: number | null
  /** Per-database cap; -1 means "no limit of its own". */
  connectionLimit: number | null
  commitsPerSec: number | null
  rollbacksPerSec: number | null
  /** Share of transactions that rolled back — an application-level signal. */
  rollbackPct: number | null
  /** Share of block reads served from shared buffers rather than disk. */
  cacheHitPct: number | null
  tuples: {
    fetched: number | null
    inserted: number | null
    updated: number | null
    deleted: number | null
  }
  deadlocks: number | null
  tempBytes: number | null
  /** Every database on the cluster, so one app's size has something to mean. */
  cluster: { label: string; value: number }[]
}

export const NO_DATABASE: AppDatabase = {
  sizeBytes: null,
  sizeTrend: [],
  connections: null,
  maxConnections: null,
  connectionLimit: null,
  commitsPerSec: null,
  rollbacksPerSec: null,
  rollbackPct: null,
  cacheHitPct: null,
  tuples: { fetched: null, inserted: null, updated: null, deleted: null },
  deadlocks: null,
  tempBytes: null,
  cluster: [],
}

/**
 * The VPN an app's traffic exits through.
 *
 * An egress app borrows a gluetun container's whole network namespace, so
 * "the app's VPN" is really that gluetun instance — and every instance is
 * scraped under a prometheus job named after its container
 * (`scrapeJob ? name` in nix/platform/lib/gluetun-lib.nix). That naming is
 * what lets this take the container name straight off the app record instead of keeping
 * a second table of control-API ports.
 */
export type AppVpn = {
  up: boolean | null
  ip: string | null
  city: string | null
  country: string | null
  /** Only ProtonVPN's port-forwarding instances have one. */
  forwardedPort: number | null
  uptime24h: number | null
  /** 24 hours of the up/down gauge, for the strip. */
  history: number[]
}

export const NO_VPN: AppVpn = {
  up: null,
  ip: null,
  city: null,
  country: null,
  forwardedPort: null,
  uptime24h: null,
  history: [],
}

function serviceToName(service: string | undefined): string {
  return (service ?? '').replace(/-svc@file$/, '')
}
