import { controllerInput } from '../../../core/bridge'
import type { Ctx } from '../../../core/ctx'
import { publishingFacts } from '../../../host/contract/domains/publishing'
import { feedGap } from '../../../lib/dashboard/feed-gap'
import { EMPTY_GAP, type VersionGap, versionGap } from '../../../lib/dashboard/github'
import { imageTag } from '../../../lib/dashboard/images'
import serviceFeeds from '../../../lib/feeds.json'
import { getJson, getJsonResult, type JsonResult } from '../../../lib/http'
import { CF_TUNNEL_READ, type CfTunnel, cfReadError } from './shared'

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
 * The tunnel as Cloudflare sees it.
 *
 * Every connection reports the same origin address and client version — they
 * are four sessions from one cloudflared — so those are read once rather than
 * listed four times. What genuinely varies is the edge datacentre, and the
 * pairing (two connections into each of two colos) is the redundancy actually
 * in place, so that gets counted per colo.
 */
type TunnelSummary = {
  status: string | null
  connections: number | null
  /** This house's WAN address, as Cloudflare's edge sees it arriving. */
  originIp: string | null
  /** Cloudflare's own name for the version cloudflared is running. */
  clientVersion: string | null
  /** Edge datacentres the tunnel's connections landed in. */
  edges: { colo: string; count: number }[]
  /** How long the oldest connection has been up — a proxy for last reconnect. */
  heldForSeconds: number | null
  requestsPerHour: number | null
}

function summariseTunnel(t: CfTunnel | undefined, requestsPerHour: number | null): TunnelSummary {
  const conns = t?.connections ?? []
  const byColo = new Map<string, number>()
  for (const c of conns) {
    const colo = c.colo_name ?? '?'
    byColo.set(colo, (byColo.get(colo) ?? 0) + 1)
  }

  const opened = conns
    .map((c) => (c.opened_at === undefined ? NaN : Date.parse(c.opened_at)))
    .filter((n) => Number.isFinite(n))

  return {
    status: t?.status ?? null,
    connections: t === undefined ? null : conns.length,
    originIp: conns[0]?.origin_ip ?? null,
    clientVersion: conns[0]?.client_version ?? null,
    edges: [...byColo].map(([colo, count]) => ({ colo, count })).sort((a, b) => b.count - a.count),
    // Oldest connection: the newest one may have re-established seconds ago
    // during a routine edge rotation, which says nothing about stability.
    heldForSeconds: opened.length === 0 ? null : (Date.now() - Math.min(...opened)) / 1000,
    requestsPerHour,
  }
}

/**
 * All three ways in, whichever one the page is showing.
 *
 * Every route is loaded on every visit and that is deliberate: the switch's
 * dots say which of the three is working, and dots that only knew about the
 * selected one would be dots nobody could trust. The switch is client-side,
 * so the server could not know which to fetch anyway.
 *
 * The Cloudflare tunnel is fetched ONCE and handed to both consumers. It
 * answers two unrelated questions — is the tunnel healthy, and what is this
 * house's WAN address — and asking twice cost a second of wall clock for the
 * same bytes. `getJson`'s coalescer cannot help: it only shares plain GETs,
 * and this one carries an Authorization header.
 */
export async function loadInbound(ctx: Ctx): Promise<InboundData> {
  // Started, not awaited. Cloudflare's API is the slowest upstream this page
  // has — a second per call from here — so awaiting it before the fan-out put
  // that second in front of everything else instead of alongside it. The
  // PROMISE is handed to both consumers; each awaits it inside its own
  // Promise.all, so the one request overlaps every other query on the page.
  const cf = cfTunnel(ctx)
  const [wireguard, tunnel, ddns] = await Promise.all([
    loadWireguard(),
    loadCfTunnel(ctx, cf),
    loadDdns(ctx, cf),
  ])
  return {
    wireguard,
    tunnel,
    ddns,
    metricsState: 'pending' as const,
  }
}

type CfTunnelRead = JsonResult<{ result?: CfTunnel }>

/**
 * Cloudflare's view of the tunnel. The one place the WAN address appears.
 * Kept as a result rather than a body so both boards reading it can say WHY
 * it is empty.
 */
async function cfTunnel(ctx: Ctx): Promise<CfTunnelRead> {
  // The controller's Cloudflare reader fills every field this read gives once
  // it owns them (`network.wireguard.tunnel`): left empty, with no error.
  if (controllerInput('network.wireguard.tunnel')) return { ok: true, value: {} }
  return getJsonResult<{ result?: CfTunnel }>(
    `https://api.cloudflare.com/client/v4/accounts/${ctx.env('CF_ACCOUNT_ID') ?? ''}/cfd_tunnel/${
      ctx.env('CF_TUNNEL_ID') ?? ''
    }`,
    { headers: { Authorization: `Bearer ${ctx.secret('CF_API_TOKEN')}` } },
  )
}

// wg-easy's and ddclient's release gaps are the controller's feed reader's at
// `rust` (`network.wireguard.feeds`, lib/dashboard/feed-gap.ts).
const FEEDS = 'network.wireguard.feeds'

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
    gap: await feedGap(FEEDS, 'wg-easy/wg-easy', version),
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
 * The tunnel, from both ends of it.
 *
 * Cloudflare's API knows what the EDGE sees — is the tunnel healthy, how many
 * of its four connections are up, which datacentres they landed in, and the
 * address they arrived from, which is the only place this house's WAN IP is
 * readable at all. cloudflared's own metrics know what the LOCAL end sees —
 * how many requests it forwarded, how many failed, and the QUIC round trip to
 * the edge. Neither can answer the other's half.
 */
async function loadCfTunnel(ctx: Ctx, cfP: Promise<CfTunnelRead>): Promise<TunnelData> {
  const account = ctx.env('CF_ACCOUNT_ID') ?? ''
  const id = ctx.env('CF_TUNNEL_ID') ?? ''
  const auth = { headers: { Authorization: `Bearer ${ctx.secret('CF_API_TOKEN')}` } }

  // cloudflared's own metrics (requests, errors, in flight, round trip, the
  // daily series) are the controller's to fill.
  const [cfRead, config] = await Promise.all([
    cfP,
    // The ingress rules, which are the literal answer to "what can be reached
    // from outside" — generated from every webApp with `exposeRemotely`, so
    // this is a readback of that decision rather than a restatement of it.
    // The controller's Cloudflare reader fills them once it owns them
    // (`network.wireguard.ingress`).
    controllerInput('network.wireguard.ingress')
      ? {
          ok: true as const,
          value: {} as {
            result?: { config?: { ingress?: { hostname?: string; service?: string }[] } }
          },
        }
      : getJsonResult<{
          result?: { config?: { ingress?: { hostname?: string; service?: string }[] } }
        }>(
          `https://api.cloudflare.com/client/v4/accounts/${account}/cfd_tunnel/${id}/configurations`,
          auth,
        ),
  ])
  const rph = null

  const summary = summariseTunnel(cfRead.ok ? cfRead.value.result : undefined, rph)
  const version = summary.clientVersion

  return {
    version,
    // cloudflared tags releases by date — `2026.7.3` — so the default
    // three-number pattern matches without help.
    // At `rust` the controller reads the tunnel and fills its gap too.
    gap: controllerInput('network.wireguard.tunnel')
      ? EMPTY_GAP
      : await versionGap('cloudflare/cloudflared', version),
    status: summary.status,
    connections: summary.connections,
    originIp: summary.originIp,
    edges: summary.edges,
    heldForSeconds: summary.heldForSeconds,
    // Already milliseconds — quic-go reports these in ms, and the readings
    // (3-8, to a Buenos Aires edge from Buenos Aires) are only sane on that
    // reading. Dividing by anything produced 5 nanoseconds.
    rttMs: null,
    requestsPerHour: rph,
    errors: null,
    inFlight: null,
    daily: [],
    published: (config.ok ? (config.value.result?.config?.ingress ?? []) : [])
      // The last rule is the catch-all, which has no hostname and is not a
      // published name — dropping it is what makes this list a list of names.
      .filter((r) => r.hostname !== undefined && r.hostname !== '')
      .map((r) => ({ hostname: r.hostname ?? '', service: r.service ?? '' }))
      .sort((a, b) => a.hostname.localeCompare(b.hostname)),
    // The prometheus half keeps drawing through this, which is exactly what
    // made a refused token look like a quiet tunnel; so it is said out loud.
    cfError: cfReadError(ctx, cfRead, CF_TUNNEL_READ) ?? cfReadError(ctx, config, CF_TUNNEL_READ),
  }
}

// ── Coming in: the address itself ──────────────────────────────────────────

/** Public DNS, asked over HTTPS so the LAN resolver cannot answer for it. */
async function resolvePublic(name: string): Promise<{ ip: string | null; ttl: number | null }> {
  if (name === '') return { ip: null, ttl: null }
  // 1.1.1.1 directly, NOT this box's resolver: pi-hole short-circuits
  // `*.<baseDomain>` to the LAN address so the LAN never leaves the house for its
  // own services, which is right and would make this check answer itself.
  const body = await getJson<{ Answer?: { type: number; data: string; TTL: number }[] }>(
    `https://1.1.1.1/dns-query?name=${encodeURIComponent(name)}&type=A`,
    { headers: { Accept: 'application/dns-json' } },
  )
  const a = (body?.Answer ?? []).find((r) => r.type === 1)
  return { ip: a?.data ?? null, ttl: a?.TTL ?? null }
}

async function loadDdns(ctx: Ctx, cfP: Promise<CfTunnelRead>): Promise<DdnsData> {
  const host = ctx.env('DDNS_HOST') ?? ''
  const version = ctx.env('DDCLIENT_VERSION') ?? null
  const interval = /^(\d+)s?$/.exec(ctx.env('DDNS_INTERVAL') ?? '')?.[1]

  const needs = (await publishingFacts()).directIngress

  // The log-derived half (lookup failures, the change history, the last run)
  // is the controller's to fill: `logState: 'pending'` marks it.
  const [cf, resolved, gap] = await Promise.all([
    cfP,
    // The controller asks 1.1.1.1 through its feed reader once it owns the
    // answer (`network.wireguard.resolved`).
    controllerInput('network.wireguard.resolved') ? { ip: null, ttl: null } : resolvePublic(host),
    feedGap(FEEDS, serviceFeeds['ddclient'].repo, version),
  ])

  const seconds = interval === undefined ? null : Number(interval)

  return {
    version,
    gap,
    host,
    intervalSeconds: seconds,
    resolved: resolved.ip,
    ttl: resolved.ttl,
    actual: cf.ok ? (cf.value.result?.connections?.[0]?.origin_ip ?? null) : null,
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
