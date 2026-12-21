import type { Ctx } from '../../../core/ctx'
import { publishingFacts } from '../../../host/contract/domains/publishing'
import { pendingGap } from '../../../lib/dashboard/feed-gap'
import { EMPTY_GAP, type VersionGap } from '../../../lib/dashboard/github'
import { imageTag } from '../../../lib/dashboard/images'

/**
 * One WireGuard peer, as wg-easy's exporter reports it.
 *
 * The handshake is the only liveness there is: WireGuard is connectionless,
 * so a peer is "connected" exactly in the sense that it exchanged a handshake
 * recently. A phone on the far side of a sleep cycle is not down.
 */
type Peer = {
  name: string
  ipv4: string | null
  enabled: boolean
  /** Null for a peer that has never completed one — see loadWgPeers. */
  handshakeAgo: number | null
  rx: number
  tx: number
}

type WireguardData = {
  version: string | null
  gap: VersionGap
  counts: { configured: number | null; enabled: number | null; connected: number | null }
  peers: Peer[]
  /** Peak simultaneous peers per day, oldest first. */
  daily: { date: string; peers: number }[]
  /**
   * Where wg-easy's UI lives, read from the nix manifest.
   *
   * Not typed out here, and the reason is that typing it out is how this page
   * shipped a link to a hostname that does not exist. Every published name is
   * already in the publishing export, keyed by the webApp that owns it, so the page
   * can ask rather than remember — and a rename moves the link with it.
   */
  url: string | null
}

/** The Cloudflare tunnel, from Cloudflare's side and cloudflared's own. */
type TunnelData = {
  version: string | null
  gap: VersionGap
  status: string | null
  /** How many of the four HA connections are up, per Cloudflare. */
  connections: number | null
  /** This house's WAN address, as the edge sees it arriving. */
  originIp: string | null
  edges: { colo: string; count: number }[]
  heldForSeconds: number | null
  /** Round trip to the edge, from cloudflared's own QUIC stats. */
  rttMs: number | null
  requestsPerHour: number | null
  errors: number | null
  inFlight: number | null
  /** Requests per day through the tunnel, oldest first. */
  daily: { date: string; requests: number }[]
  /** Every hostname the tunnel will answer for — its ingress rules. */
  published: { hostname: string; service: string }[]
  /** Why Cloudflare's half of the board is empty, when it is. Null when both reads worked. */
  cfError: string | null
}

/**
 * The third way in: no proxy at all, just this house's address.
 *
 * The tunnel carries HTTP and nothing else, so anything speaking another
 * protocol has to be dialled directly — and a home connection's address
 * moves. `nix/platform/ddclient` is what keeps a name pointed at it, and this is
 * the page that says whether it is currently pointed at the right one.
 */
type DdnsData = {
  logAsOf?: number
  logState?: 'pending' | MetricState
  version: string | null
  gap: VersionGap
  host: string
  /** Every N seconds ddclient re-checks, from the service definition. */
  intervalSeconds: number | null
  /** What the world resolves the name to, asked of a public resolver. */
  resolved: string | null
  ttl: number | null
  /**
   * What the address ACTUALLY is, per Cloudflare's view of the tunnel.
   *
   * The one place on this box that can answer it: everything here is behind
   * NAT and sees the LAN address. Comparing the two is the whole check — a name
   * pointed at a stale address is a Factorio server nobody can join, with no
   * error anywhere.
   */
  actual: string | null
  /** When ddclient last ran, and when the timer fires next. Epoch ms. */
  lastRunAt: number | null
  nextRunAt: number | null
  /**
   * Every address this name has been pointed at, newest first.
   *
   * ddclient logs a line only when it CHANGES the record, so this is exactly
   * the change history and nothing else — no rows for the ~8,600 runs a month
   * that found nothing to do. Bounded by Loki's thirty-day retention and by
   * `ctx.loki.entries`' default of 40 lines.
   */
  history: { at: number; ip: string; heldDays: number | null }[]
  /** ddclient runs that could not work out the address, by window. */
  lookupFailures: { day: number | null; week: number | null; month: number | null }
  /** Whether anything alerts when that happens. See fleet.monitoredJobs. */
  monitored: boolean
  /** What needs the address, from fleet.directIngress. */
  needs: { name: string; port: number; proto: string; note: string }[]
}

type MetricState = 'available' | 'unavailable' | 'disabled'
export type InboundData = {
  metricsState?: 'pending' | { current: MetricState; history: MetricState }
  metricsAsOf?: number
  wireguard: WireguardData
  tunnel: TunnelData
  ddns: DdnsData
}

/**
 * All three ways in, whichever one the page is showing.
 *
 * Every route is loaded on every visit and that is deliberate: the switch's
 * dots say which of the three is working, and dots that only knew about the
 * selected one would be dots nobody could trust. The switch is client-side,
 * so the server could not know which to fetch anyway.
 *
 * Cloudflare's view of the tunnel, its ingress rules and the address the edge
 * sees this house dial from are the controller's Cloudflare reader's
 * (`network.wireguard.tunnel`, `network.wireguard.ingress`): it fills each
 * field this leaves at its failed-read value. 6.1.6 removed the app's reads.
 */
export async function loadInbound(ctx: Ctx): Promise<InboundData> {
  const [wireguard, ddns] = await Promise.all([loadWireguard(), loadDdns(ctx)])
  return {
    wireguard,
    tunnel: emptyTunnel(),
    ddns,
    metricsState: 'pending' as const,
  }
}

// ── WireGuard: the way in ──────────────────────────────────────────────────

/**
 * wg-easy, read entirely from its Prometheus endpoint.
 *
 * Not from its API, and that is a property of the software rather than a
 * shortcut: wg-easy v2 requires a TOTP code on `/api/session`, so there is no
 * unattended credential login to be had. The exporter it publishes is
 * unauthenticated on the same container and carries everything this page
 * shows — peers, their addresses, their handshakes and their byte counters.
 *
 * The version comes from nix for the same reason: nothing a read-only caller
 * can reach reports it, so the tag the image is pinned to IS the version.
 */
async function loadWireguard(): Promise<WireguardData> {
  const version = await imageTag('wg-easy')
  const publishing = await publishingFacts()

  return {
    version,
    // The controller's feed reader fills it (`network.wireguard.feeds`).
    gap: pendingGap(version),
    // The exporter's counts, peers and daily peak: the controller fills them.
    counts: { configured: null, enabled: null, connected: null },
    peers: [],
    daily: [],
    url:
      publishing.webApps['wg-easy'] === undefined
        ? null
        : `https://${publishing.webApps['wg-easy'].hostname}`,
  }
}

// ── Coming in: the Cloudflare tunnel ───────────────────────────────────────

/**
 * The tunnel, from both ends of it: Cloudflare's view of the edge and
 * cloudflared's own metrics, both the controller's to fill. Every field starts
 * at the value a failed read leaves.
 */
function emptyTunnel(): TunnelData {
  return {
    version: null,
    // The controller fills the release gap (`network.wireguard.tunnel`).
    gap: EMPTY_GAP,
    status: null,
    connections: null,
    originIp: null,
    edges: [],
    heldForSeconds: null,
    rttMs: null,
    requestsPerHour: null,
    errors: null,
    inFlight: null,
    daily: [],
    published: [],
    cfError: null,
  }
}

async function loadDdns(ctx: Ctx): Promise<DdnsData> {
  const host = ctx.env('DDNS_HOST') ?? ''
  const version = ctx.env('DDCLIENT_VERSION') ?? null
  const interval = /^(\d+)s?$/.exec(ctx.env('DDNS_INTERVAL') ?? '')?.[1]

  const needs = (await publishingFacts()).directIngress

  // The log-derived half (lookup failures, the change history, the last run)
  // is the controller's to fill: `logState: 'pending'` marks it. So is the
  // address the edge sees (`network.wireguard.tunnel`) and 1.1.1.1's answer
  // (`network.wireguard.resolved`, its feed reader).
  const seconds = interval === undefined ? null : Number(interval)

  return {
    version,
    // The controller's feed reader fills it (`network.wireguard.feeds`).
    gap: pendingGap(version),
    host,
    intervalSeconds: seconds,
    resolved: null,
    ttl: null,
    actual: null,
    lastRunAt: null,
    nextRunAt: null,
    history: [],
    logState: 'pending' as const,
    lookupFailures: { day: null, week: null, month: null },
    // Nothing in fleet.monitoredJobs names it, and the unit exits 0 on the
    // failure above anyway — so an OnFailure hook would not have fired either.
    monitored: false,
    needs: needs.sort((a, b) => a.port - b.port),
  }
}
