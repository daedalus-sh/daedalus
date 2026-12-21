// The two registries every app on this box is built out of.
//
// They belong under Apps rather than in a category of their own because they
// are not a subject area — they are shared build infrastructure, and their
// only consumer is the app list beside them. zot holds the images the deploy
// timer pulls; verdaccio holds the npm packages the image builds resolve. When a
// deploy stops moving, one of these two is usually why.
//
// A loader per registry rather than one for both: they are separate tabs now,
// and a tab should not wait on the other one's upstream to render.
//
// Neither is read here. zot's catalog and Verdaccio's package counts are the
// controller's (`registry.images.catalog`, `registry.packages.stats`, the
// modules reader), the scraped counts its metrics reader's and the versions
// its feed reader's: each fills the fields these leave as a failed read
// leaves them. 6.1.6 removed the app's reads.

import type { Ctx } from '../../core/ctx'
import { EMPTY_GAP, type VersionGap } from '../dashboard/github'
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

/** What these loaders use of the Ctx. */
type Reads = Pick<Ctx, 'hosts'>

export async function loadImages(ctx: Reads): Promise<ImagesData> {
  return {
    repositories: [],
    cachedRepos: [],
    storageBytes: null,
    metricsState: 'pending' as const,
    byRepo: [],
    pulls: [],
    pushes: null,
    requestsPerHour: null,
    errorsPerHour: null,
    version: null,
    gap: EMPTY_GAP,
    reachable: false,
    url: ctx.hosts.base('registry'),
  }
}

export async function loadPackages(ctx: Reads): Promise<PackagesData> {
  return {
    published: null,
    cached: null,
    versions: null,
    withTarball: null,
    multiVersion: null,
    // Verdaccio has no prometheus endpoint (upstream #1815): the rates are
    // traefik's, through the controller (`registry-packages`).
    requestsPerHour: null,
    errorsPerHour: null,
    running: { version: null, source: 'unknown', revision: null },
    gap: EMPTY_GAP,
    metricsState: 'pending' as const,
    reachable: false,
    url: ctx.hosts.base('verdaccio'),
  }
}
