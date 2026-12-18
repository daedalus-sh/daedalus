import { controllerFills, controllerInput } from '../../../core/bridge'
import type { Ctx } from '../../../core/ctx'
import { type PublishingFacts, publishingFacts } from '../../../host/contract/domains/publishing'
import { controlOrigin } from '../../../lib/contract/vpn-egress'
import { feedGap } from '../../../lib/dashboard/feed-gap'
import {
  type CommitGap,
  commitsSince,
  EMPTY_COMMITS,
  EMPTY_GAP,
  type VersionGap,
} from '../../../lib/dashboard/github'
import { getJson } from '../../../lib/http'
import { releases } from '../releases'

/** One declared tunnel (fleet.vpnEgress), as the publishing export carries it. */
type VpnEgress = PublishingFacts['vpnEgress'][number]

/**
 * One VPN egress tunnel.
 *
 * Assembled from three sources that each know something the others cannot:
 * nix (what the tunnel is for, when its key dies, where the runbook is),
 * gluetun's control API (where it currently comes out), and prometheus (how
 * reliable it has been, and what is riding it right now).
 */
type Tunnel = {
  key: string
  subject: string
  container: string
  exporter: string
  provider: string
  runbook: string
  portForwarding: boolean
  up: boolean | null
  /** Days until the WireGuard key expires. Negative once it has. */
  expiryDays: number
  keyExpiry: string
  /** Where this tunnel surfaces, from gluetun's public-IP lookup. */
  exit: {
    ip: string | null
    country: string | null
    city: string | null
    region: string | null
    org: string | null
    timezone: string | null
  }
  /** The provider-forwarded port, when this instance asks for one. */
  port: number | null
  /** Share of the last 7 days the tunnel reported itself up. */
  uptime7d: number | null
  /** Same, per day, oldest first — the shape a drop actually has. */
  daily: { date: string; uptime: number }[]
  /** Containers sharing this netns, so they lose the network with it. */
  tenants: { name: string; up: boolean | null }[]
}

export type OutboundData = {
  tunnels: Tunnel[]
  /**
   * The software, which is shared by every tunnel on the page.
   *
   * Every instance `mkGluetunInstance` creates reads the same two pins,
   * `fleet.gluetun.image` and `fleet.gluetun.exporterImage` — so however many
   * tunnels are declared, they are always the same two builds. Reporting them
   * per tunnel would print the same answer twice and invite the reader to
   * check whether they differ.
   */
  gluetun: CommitGap
  exporter: VersionGap
  note: string | null
}

// ── Egress: the ways out ───────────────────────────────────────────────────

/**
 * One entry per gluetun instance, from `fleet.vpnEgress`.
 *
 * The list is nix's, deliberately: a third tunnel registers itself from the
 * `mkGluetunInstance` call that creates it, so this page grows without being
 * told. Everything time-varying is fetched per instance and in parallel —
 * where it comes out now, how reliable it has been, and which containers are
 * currently sharing its namespace.
 */
export async function loadOutbound(ctx: Ctx): Promise<OutboundData> {
  const declared = (await publishingFacts()).vpnEgress

  if (declared.length === 0) {
    return {
      tunnels: [],
      gluetun: EMPTY_COMMITS,
      exporter: EMPTY_GAP,
      note:
        'No VPN egress declared. The list comes from fleet.vpnEgress, which ' +
        'mkGluetunInstance fills in. See platform/gluetun-lib.nix.',
    }
  }

  const [tunnels, gluetun, exporter] = await Promise.all([
    Promise.all(declared.map((d) => loadTunnel(ctx, d))),
    // The first instance's banner speaks for all — see `OutboundData.gluetun`.
    gluetunBuild(ctx, declared[0]?.container ?? ''),
    // No running version to compare against, deliberately unfaked: the image
    // is a digest-pinned `:latest` and the exporter prints no version in its
    // log, serves none on /metrics, and has no endpoint that would say. So
    // this lists what EXISTS and the panel says it cannot tell you which of it
    // is running — which is the true statement, and still tells you a release
    // came out.
    feedGap(FEEDS, releases['gluetun-exporter'].repo, null, releases['gluetun-exporter'].opts),
  ])

  return {
    tunnels,
    gluetun,
    exporter,
    note: null,
    ...controllerFills({ metricsState: 'pending' }),
  }
}

// The exporter's release gap is the controller's feed reader's at `rust`
// (`network.outbound.feeds`, lib/dashboard/feed-gap.ts); gluetun's banner and
// the commits since it are its log and feed readers' (`network.outbound.gluetun.loki`).
const FEEDS = 'network.outbound.feeds'

/** The commit gluetun states in its startup banner, and master since it. */
async function gluetunBuild(ctx: Ctx, container: string): Promise<CommitGap> {
  // At `rust` the controller reads the banner and the commits since it.
  if (container === '' || controllerInput('network.outbound.gluetun.loki')) return EMPTY_COMMITS
  const banner = await ctx.loki.latest(
    `{container=${JSON.stringify(container)}} |= "Running version"`,
  )
  // `Running version latest built on 2026-07-29T…Z (commit b00279b) on Linux …`
  const commit = /\(commit ([0-9a-f]{7,40})\)/.exec(banner ?? '')?.[1] ?? null
  return commitsSince(releases.gluetun.repo, commit, releases.gluetun.branch)
}

// The controller fills each tunnel's state, uptime and daily history, and its
// tenants' liveness (`network.outbound.metrics`), joined on `metricsJob`.
async function loadTunnel(ctx: Ctx, d: VpnEgress): Promise<Tunnel> {
  const control = controlOrigin(d, ctx.hosts.hc)
  // The controller reads both once it owns them (`network.outbound.exits`).
  const owned = controllerInput('network.outbound.exits')
  const [ip, port] = await Promise.all([
    // Where this tunnel surfaces, as gluetun's public-IP lookup found it.
    // Nothing on this box can answer it locally — the container sees a tun0
    // with a private address, and the exit address is only knowable from
    // outside.
    owned
      ? null
      : getJson<{
          public_ip?: string
          country?: string
          city?: string
          region?: string
          organization?: string
          timezone?: string
        }>(`${control}/v1/publicip/ip`),
    !owned && d.portForwarding ? getJson<{ port?: number }>(`${control}/v1/portforward`) : null,
  ])

  const expiry = Date.parse(`${d.keyExpiry}T00:00:00Z`)

  return {
    // Private join key removed by the controller before the response.
    ...controllerFills({ metricsJob: d.job }),
    key: d.container,
    subject: d.subject,
    provider: d.provider,
    container: d.container,
    exporter: d.exporter,
    runbook: d.runbook,
    portForwarding: d.portForwarding,
    up: null,
    keyExpiry: d.keyExpiry,
    expiryDays: Math.round((expiry - Date.now()) / 86400_000),
    exit: {
      ip: ip?.public_ip ?? null,
      country: ip?.country ?? null,
      city: ip?.city ?? null,
      region: ip?.region ?? null,
      // "AS9009 M247 Europe SRL" — the provider's carrier, which is what an
      // observer on the far side actually sees this traffic as.
      org: ip?.organization ?? null,
      timezone: ip?.timezone ?? null,
    },
    // A forwarded port of 0 is gluetun for "none yet", not port zero.
    port: port?.port !== undefined && port.port > 0 ? port.port : null,
    uptime7d: null,
    daily: [],
    // The exporter is in the list because it genuinely rides the tunnel, and
    // dropping it would misreport what a tunnel outage takes down.
    tenants: d.tenants.map((name) => ({ name, up: null })),
  }
}
