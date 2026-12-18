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
// Both are read through traefik on their published hostnames: daedalus sits on
// a private bridge (auth.isolated), so it cannot dial them by container DNS.
// The counts that prometheus already scrapes come from prometheus, for the
// usual reason — it is one round trip for a number the box is collecting
// anyway.

import { controllerInput } from '../../core/bridge'
import type { Ctx } from '../../core/ctx'
import { EMPTY_GAP, type VersionGap, versionGap } from '../dashboard/github'
import { imageVersion, type RunningVersion } from '../dashboard/images'
import serviceFeeds from '../feeds.json'

// One shared Verdaccio cache scan takes about six seconds when cold.
// A short retry restarts the HTTP request while the same scan is running.
const STATS_ATTEMPTS = [7000]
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
type Reads = Pick<Ctx, 'hosts' | 'http' | 'prom'>

export async function loadImages(ctx: Reads): Promise<ImagesData> {
  const base = ctx.hosts.base
  // Storage, pulls, pushes and the request rates are the controller's to fill
  // (`registry-images`). The catalog and the version are its too when it
  // names them (`registry.images.catalog`, `registry.images.version`): then
  // they read as a failed read gives, and it fills them.
  const ownCatalog = controllerInput('registry.images.catalog')
  const ownVersion = controllerInput('registry.images.version')
  const [catalog, info] = await Promise.all([
    // Anonymous read is deliberately allowed on zot (nix/modules/registry), which is
    // what lets this work with no credential at all.
    ownCatalog
      ? Promise.resolve(null)
      : ctx.http.getJson<{ repositories?: string[] }>(`${base('registry')}/v2/_catalog`),
    ownVersion ? Promise.resolve([]) : ctx.prom.vector('zot_info'),
  ])

  const repos = catalog?.repositories ?? []
  // zot reports its build as a label on a zero-valued info gauge; the `commit`
  // label carries the real version, `version` is the metadata schema's.
  const version = info[0]?.metric.commit?.split('-')[0] ?? null

  return {
    // `cache/<app>` is the pull-through copy of an upstream base image, not
    // something built here. Counting them together would report four
    // repositories for two apps.
    repositories: repos.filter((r) => !r.startsWith('cache/')),
    cachedRepos: repos.filter((r) => r.startsWith('cache/')),
    storageBytes: null,
    metricsState: 'pending' as const,
    byRepo: [],
    pulls: [],
    pushes: null,
    requestsPerHour: null,
    errorsPerHour: null,
    version,
    gap: ownVersion ? EMPTY_GAP : await versionGap('project-zot/zot', version),
    reachable: catalog !== null,
    url: base('registry'),
  }
}

export async function loadPackages(ctx: Reads): Promise<PackagesData> {
  const base = ctx.hosts.base
  const ownStats = controllerInput('registry.packages.stats')
  const ownVersion = controllerInput('registry.packages.version')
  const [npm, release] = await Promise.all([
    // Served by the cached-packages plugin (nix/modules/verdaccio/assets):
    // verdaccio's own /-/v1/search saturates at that endpoint's 250-result cap
    // and cannot tell a package published here from one pulled off npmjs.
    ownStats
      ? Promise.resolve(null)
      : ctx.http.getJson<{
          published?: number
          cached?: number
          cachedVersions?: number
          cachedWithTarball?: number
          multiVersion?: number
        }>(`${base('verdaccio')}/-/cached-packages/stats`, {}, STATS_ATTEMPTS),
    // The image is built here (mkLocalImage), so the running version is the
    // tag nix pinned rather than anything the container reports.
    // The pin and its gap are the controller's when it names them: then the
    // unknown version a failed read gives.
    ownVersion
      ? Promise.resolve({
          running: { version: null, source: 'unknown' as const, revision: null },
          gap: EMPTY_GAP,
        })
      : imageVersion('verdaccio').then(async (running) => ({
          running,
          gap: await versionGap(serviceFeeds['verdaccio'].repo, running.version),
        })),
  ])

  return {
    published: npm?.published ?? null,
    cached: npm?.cached ?? null,
    versions: npm?.cachedVersions ?? null,
    withTarball: npm?.cachedWithTarball ?? null,
    multiVersion: npm?.multiVersion ?? null,
    // Request and error rates come from traefik, through the controller
    // (`registry-packages`): verdaccio has no prometheus endpoint (upstream #1815).
    requestsPerHour: null,
    errorsPerHour: null,
    ...release,
    metricsState: 'pending' as const,
    reachable: npm !== null,
    url: base('verdaccio'),
  }
}
