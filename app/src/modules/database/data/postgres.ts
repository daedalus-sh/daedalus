import { controllerInput } from '../../../core/bridge'
import { EMPTY_GAP, type VersionGap, versionGap } from '../../../lib/dashboard/github'
import { imageTag } from '../../../lib/dashboard/images'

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

export async function loadPostgres(): Promise<PostgresData> {
  // The cluster's figures are the controller's to fill
  // (`database.postgres.metrics`), and so are the version and its release gap
  // (`database.postgres.version`, from `pg_static`).
  const mcp = await mcpServer()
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
    version: null,
    gap: EMPTY_GAP,
    up: null,
    mcp,
  }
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
