import type { ReplicationPair } from '../../../lib/dashboard/host-facts'

/**
 * What survives this machine, and what does not.
 *
 * The second half is the point and is the reason this is a tab rather than a
 * panel on Pools. Replication is easy to show and easy to believe: syncoid
 * exits 0 on a run that copied nothing, the replica MIRRORS the source rather
 * than archiving it, and both pools are in the same box on the same shelf. The
 * list of things no snapshot covers is the honest other half.
 */
export type BackupsData = {
  pairs: ReplicationPair[]
  /** Datasets enrolled in snapshots, and those deliberately not. */
  coverage: {
    name: string
    snapshots: number
    usedBytes: number
  }[]
  unsnapshotted: {
    name: string
    usedBytes: number
  }[]
  totalReplicatedBytes: number
}
