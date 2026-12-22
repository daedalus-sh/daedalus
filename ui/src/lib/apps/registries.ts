import type { VersionGap } from '../dashboard/github'
import type { RunningVersion } from '../dashboard/images'

type Observed = {
  metricsState?: 'pending' | 'available' | 'unavailable' | 'disabled'
  metricsAsOf?: number
}

export type ImagesData = Observed & {
  /** Repositories that are apps built here, `cache/*` excluded. */
  repositories: string[]
  /** Pull-through cache entries — upstream images, not ours. */
  cachedRepos: string[]
  storageBytes: number | null
  /** On-disk bytes per repository, largest first. */
  byRepo: { label: string; value: number }[]
  /** Manifest pulls since zot last started. */
  pulls: { label: string; value: number }[]
  pushes: number | null
  requestsPerHour: number | null
  errorsPerHour: number | null
  version: string | null
  gap: VersionGap
  reachable: boolean
  /** Where it is published, from the manifest — the header's link. */
  url: string
}

export type PackagesData = Observed & {
  published: number | null
  cached: number | null
  versions: number | null
  withTarball: number | null
  multiVersion: number | null
  /** Requests through traefik — verdaccio publishes no metrics of its own. */
  requestsPerHour: number | null
  errorsPerHour: number | null
  running: RunningVersion
  gap: VersionGap
  reachable: boolean
  url: string
}
