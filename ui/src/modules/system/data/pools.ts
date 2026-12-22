import type { DatasetFacts, ZpoolFacts } from '../../../lib/dashboard/host-facts'

/* ── Pools ────────────────────────────────────────────────────────────── */

export type PoolsData = {
  pools: ZpoolFacts[]
  datasets: DatasetFacts[]
  /** Total snapshot bytes across every dataset — the growth to watch. */
  snapshotBytes: number
  snapshots: number
}
