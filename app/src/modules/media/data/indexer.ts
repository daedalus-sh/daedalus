import { pendingGap } from '../../../lib/dashboard/feed-gap'
import type { VersionGap } from '../../../lib/dashboard/github'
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

/**
 * Prowlarr, as the controller reads it (`media.indexer.prowlarr`, the modules
 * reader with Prowlarr's own key): it fills every field this leaves at its
 * failed-read value. 6.1.6 removed the app's reads and the key.
 */
export async function loadProwlarr(): Promise<ProwlarrData> {
  return {
    version: null,
    // The release gap is the controller's feed reader's
    // (`media.indexer.feeds`, lib/dashboard/feed-gap.ts).
    gap: pendingGap(null),
    health: [],
    counts: { enabled: null, disabled: null },
    indexers: [],
  }
}
