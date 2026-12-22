import type { VersionGap } from '../../../lib/dashboard/github'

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
  /** The release gap, from postgresql.org rather than GitHub; the controller fills it (`database.postgres.version`). */
  gap: VersionGap
  /** The read-only MCP server over the cluster (role claude_ro), when the host runs one: mcp-app-db. */
  mcp: {
    version: string | null
    gap: VersionGap
  } | null
}
