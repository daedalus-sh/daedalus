import type { VersionGap } from '../../../lib/dashboard/github'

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
  counts: {
    configured: number | null
    enabled: number | null
    connected: number | null
  }
  peers: Peer[]
  /** Peak simultaneous peers per day, oldest first. */
  daily: {
    date: string
    peers: number
  }[]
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
  edges: {
    colo: string
    count: number
  }[]
  heldForSeconds: number | null
  /** Round trip to the edge, from cloudflared's own QUIC stats. */
  rttMs: number | null
  requestsPerHour: number | null
  errors: number | null
  inFlight: number | null
  /** Requests per day through the tunnel, oldest first. */
  daily: {
    date: string
    requests: number
  }[]
  /** Every hostname the tunnel will answer for — its ingress rules. */
  published: {
    hostname: string
    service: string
  }[]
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
  history: {
    at: number
    ip: string
    heldDays: number | null
  }[]
  /** ddclient runs that could not work out the address, by window. */
  lookupFailures: {
    day: number | null
    week: number | null
    month: number | null
  }
  /** Whether anything alerts when that happens. See fleet.monitoredJobs. */
  monitored: boolean
  /** What needs the address, from fleet.directIngress. */
  needs: {
    name: string
    port: number
    proto: string
    note: string
  }[]
}

type MetricState = 'available' | 'unavailable' | 'disabled'

export type InboundData = {
  metricsState?:
    | 'pending'
    | {
        current: MetricState
        history: MetricState
      }
  metricsAsOf?: number
  wireguard: WireguardData
  tunnel: TunnelData
  ddns: DdnsData
}
