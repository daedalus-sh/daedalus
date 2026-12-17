import { controllerInput } from '../../../core/bridge'
import type { Ctx } from '../../../core/ctx'
import { type VersionGap, versionGap } from '../../../lib/dashboard/github'
import { imageTag } from '../../../lib/dashboard/images'
import { postgresGap } from '../../../lib/dashboard/postgres'

/* ── Postgres ─────────────────────────────────────────────────────────── */

/**
 * The shared Postgres cluster, which every app on this box is a tenant of.
 *
 * Size alone answers "what is big" and none of the questions you actually
 * have about a cluster: whether it is serving from cache, whether anything is
 * stuck in a transaction, whether a tenant is rolling back more than it
 * commits. postgres_exporter publishes all of those.
 */
export type PostgresData = {
  metricsState?: 'pending' | 'disabled' | 'available' | 'unavailable'
  metricsAsOf?: number
  databases: {
    name: string
    sizeBytes: number
    connections: number | null
    /** Buffer-cache hit rate. Below ~99% on a box this size means seeks. */
    cacheHitPct: number | null
    commits: number | null
    rollbacks: number | null
    deadlocks: number | null
  }[]
  totals: {
    sizeBytes: number
    connections: number | null
    maxConnections: number | null
    /** Longest running transaction, seconds. The stuck-query signal. */
    longestTxSeconds: number | null
    locks: number | null
    tempBytes: number | null
  }
  version: string | null
  up: boolean | null
  /** The release gap, from postgresql.org rather than GitHub — lib/dashboard/postgres.ts says why. */
  gap: VersionGap
  /** The read-only MCP server over the cluster (role claude_ro), when the host runs one: mcp-app-db. */
  mcp: { version: string | null; gap: VersionGap } | null
}

export async function loadPostgres(ctx: Ctx): Promise<PostgresData> {
  if (ctx.prom.controllerMetric === 'postgres') {
    // Release comparison is still tied to the version lookup.
    const [version, mcp] = await Promise.all([ownVersion(ctx), mcpServer()])
    return {
      metricsState: 'pending',
      databases: [],
      totals: {
        sizeBytes: 0,
        connections: null,
        maxConnections: null,
        longestTxSeconds: null,
        locks: null,
        tempBytes: null,
      },
      version,
      gap: await postgresGap(version),
      up: null,
      mcp,
    }
  }
  const [sizes, conns, hits, reads, commits, rollbacks, deadlocks, totals, up] = await Promise.all([
    ctx.prom.vector('pg_database_size_bytes'),
    ctx.prom.vector('pg_stat_database_numbackends'),
    ctx.prom.vector('pg_stat_database_blks_hit'),
    ctx.prom.vector('pg_stat_database_blks_read'),
    ctx.prom.vector('pg_stat_database_xact_commit'),
    ctx.prom.vector('pg_stat_database_xact_rollback'),
    ctx.prom.vector('pg_stat_database_deadlocks'),
    ctx.prom.scalars({
      connections: 'sum(pg_stat_activity_count)',
      maxConnections: 'pg_settings_max_connections',
      longestTx: 'max(pg_stat_activity_max_tx_duration)',
      locks: 'sum(pg_locks_count)',
      temp: 'sum(pg_stat_database_temp_bytes)',
    }),
    ctx.prom.scalar('pg_up'),
  ])

  const version = await ownVersion(ctx)

  const by = (rows: { metric: Record<string, string>; value: [number, string] }[]) =>
    new Map(rows.map((r) => [r.metric.datname ?? '', Number(r.value[1])]))
  const c = by(conns)
  const h = by(hits)
  const rd = by(reads)
  const cm = by(commits)
  const rb = by(rollbacks)
  const dl = by(deadlocks)

  const databases = sizes
    .map((s) => {
      const name = s.metric.datname ?? '?'
      const hit = h.get(name)
      const read = rd.get(name)
      return {
        name,
        sizeBytes: Number(s.value[1]),
        connections: c.get(name) ?? null,
        cacheHitPct:
          hit === undefined || read === undefined || hit + read === 0
            ? null
            : (hit / (hit + read)) * 100,
        commits: cm.get(name) ?? null,
        rollbacks: rb.get(name) ?? null,
        deadlocks: dl.get(name) ?? null,
      }
    })
    // The two templates are real databases and appear in every metric, but
    // they are not tenants. (`postgres`, the maintenance database, is kept.)
    .filter((d) => !['template0', 'template1'].includes(d.name))
    .sort((a, b) => b.sizeBytes - a.sizeBytes)

  return {
    databases,
    totals: {
      sizeBytes: databases.reduce((n, d) => n + d.sizeBytes, 0),
      connections: totals.connections,
      maxConnections: totals.maxConnections,
      longestTxSeconds: totals.longestTx,
      locks: totals.locks,
      tempBytes: totals.temp,
    },
    version,
    gap: await postgresGap(version),
    up: up === null ? null : up === 1,
    mcp: await mcpServer(),
  }
}

async function pgVersion(ctx: Ctx): Promise<string | null> {
  const rows = await ctx.prom.vector('pg_static')
  const v = rows[0]?.metric.short_version ?? rows[0]?.metric.version ?? null
  return v === null ? null : v.split(' ').slice(0, 2).join(' ')
}

/**
 * The read-only MCP server's pin, or null on a host that runs none — or
 * when the controller reads it (`database.postgres.mcp`) and fills it.
 */
async function mcpServer(): Promise<PostgresData['mcp']> {
  if (controllerInput('database.postgres.mcp')) return null
  const version = await imageTag('mcp-app-db')
  return version === null
    ? null
    : { version, gap: await versionGap('crystaldba/postgres-mcp', version) }
}

/**
 * The version, unless the controller reads it (`database.postgres.version`):
 * then null, as a failed read gives, and with it the empty gap — the
 * controller fills both.
 */
function ownVersion(ctx: Ctx): Promise<string | null> {
  return controllerInput('database.postgres.version') ? Promise.resolve(null) : pgVersion(ctx)
}
