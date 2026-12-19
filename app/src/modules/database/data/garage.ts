import { controllerInput } from '../../../core/bridge'
import type { Ctx } from '../../../core/ctx'
import { EMPTY_GAP, type VersionGap, versionGap } from '../../../lib/dashboard/github'
import { imageVersion } from '../../../lib/dashboard/images'

/* ── Garage ───────────────────────────────────────────────────────────── */

/**
 * The shared object store, which every app with Object storage on is a tenant
 * of: one bucket and one access key each.
 *
 * Pure prometheus, like the Postgres tab. Garage exports its cluster, API and
 * block metrics itself; what it does NOT export is anything per bucket — that
 * lives only in its admin API — so nix/modules/garage copies each bucket's
 * usage into node-exporter's textfile collector every five minutes
 * (`garage_bucket_*`). The page never holds an admin credential.
 */
export type GarageData = {
  metricsState?: 'pending' | 'disabled' | 'available' | 'unavailable'
  metricsAsOf?: number
  buckets: {
    name: string
    bytes: number
    objects: number | null
    /** Uploads begun and never completed or aborted — a client that died mid-upload. */
    unfinishedUploads: number | null
    unfinishedBytes: number | null
    quotaBytes: number | null
    /** Keys holding any permission. A tenant's bucket has exactly one. */
    keys: number | null
  }[]
  totals: {
    bytes: number
    objects: number | null
    /** The data volume as Garage sees it. */
    diskAvail: number | null
    diskTotal: number | null
    requestsPerHour: number | null
    errorsPerHour: number | null
    /** Blocks Garage cannot read or resync. With one copy each, an object it cannot serve. */
    erroredBlocks: number | null
    resyncQueue: number | null
  }
  /** `cluster_available`: what /health answers 503 on. Null = no scrape at all. */
  available: boolean | null
  /** Age of the bucket figures, seconds — they are copied, not scraped. */
  bucketsAge: number | null
  version: string | null
  gap: VersionGap
  /** The LAN S3 endpoint and the web console. */
  s3Url: string
  consoleUrl: string
  /**
   * The web console, garage-ui: a service of its own, with its own version,
   * releases and liveness. Null when the host runs no console.
   */
  console: { version: string | null; gap: VersionGap; up: boolean | null } | null
}

export async function loadGarage(ctx: Pick<Ctx, 'hosts'>): Promise<GarageData> {
  // The buckets, totals and liveness are the controller's to fill
  // (`database.garage.metrics`), and so are the version and its release gap
  // (`database.garage.version`, from `garage_build_info`).
  const consoleRunning = await consoleImage()
  const consoleGap = controllerInput('database.garage.console')
    ? EMPTY_GAP
    : await versionGap('Noooste/garage-ui', consoleRunning.version)
  return {
    metricsState: 'pending',
    buckets: [],
    totals: {
      bytes: 0,
      objects: null,
      diskAvail: null,
      diskTotal: null,
      requestsPerHour: null,
      errorsPerHour: null,
      erroredBlocks: null,
      resyncQueue: null,
    },
    available: null,
    bucketsAge: null,
    version: null,
    gap: EMPTY_GAP,
    s3Url: ctx.hosts.base('s3'),
    consoleUrl: ctx.hosts.base('garage'),
    console: { version: consoleRunning.version, gap: consoleGap, up: null },
  }
}

/** garage-ui's running version, unless the controller reads it. */
function consoleImage() {
  return controllerInput('database.garage.console')
    ? Promise.resolve({ version: null })
    : imageVersion('garage-ui')
}
