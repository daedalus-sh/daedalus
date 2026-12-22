import type { VersionGap } from '../../../lib/dashboard/github'
import type { ArrData } from './wanted'

export type ProwlarrData = {
  version: string | null
  gap: VersionGap
  health: ArrData['health']
  counts: {
    enabled: number | null
    disabled: number | null
  }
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
