import { controllerInput } from '../../../core/bridge'
import type { Ctx } from '../../../core/ctx'
import { publishingFacts } from '../../../host/contract/domains/publishing'
import { getJson, getJsonResult, getText } from '../../../lib/http'
import {
  CF_TUNNEL_READ,
  type CfTunnel,
  cfReadError,
  gatewayIp,
  lanIp,
  PIHOLE,
  piholeSid,
} from './shared'

/**
 * The house network — a different subject from every tab beside it, which are
 * each one piece of software. This one is the wire.
 *
 * It keeps apart two readings of "the connection" that get used
 * interchangeably and are not the same measurement. The NIC counters say what
 * crossed the cable: a film streamed from Jellyfin to the TV is most of a
 * gigabyte of that and never touches the internet. The hourly speed test says
 * what the ISP line can carry. One is usage and the other is capacity, and
 * neither bounds the other — the wire routinely carries more than the line
 * could, because most of it never leaves the house.
 */
export type GeneralData = {
  currentAsOf?: number
  currentState?: 'pending' | 'available' | 'disabled' | 'unavailable'
  historyAsOf?: number
  historyState?:
    | 'pending'
    | Record<'line' | 'wire' | 'proxy' | 'hops', 'available' | 'unavailable' | 'disabled'>
  /** Everything crossing the network cable, internal traffic included. */
  wire: {
    inMbps: number | null
    outMbps: number | null
    /** 24 hours at 5-minute resolution. */
    inHistory: number[]
    outHistory: number[]
    inDay: number | null
    outDay: number | null
    /** What the NIC negotiated with the switch, in Mbps. */
    linkMbps: number | null
  }
  /** The ISP line, as the hourly speed test last found it. */
  line: {
    down: number | null
    up: number | null
    ping: number | null
    /** Where MySpeed itself is published, read from the manifest. */
    url: string | null
    /** 7 days of the hourly test. */
    downHistory: number[]
    upHistory: number[]
    pingHistory: number[]
  }
  /**
   * The uplink, one hop at a time.
   *
   * Two probes rather than one because together they localise a fault that
   * either alone only reports: gateway up with the internet down is the ISP,
   * both down is this box's own link.
   */
  hops: Hop[]
  router: {
    gateway: string
    lan: string
    /** This house's public address — see the note on the fetch. */
    wan: string | null
    /** Why `wan` is empty, in words a person can act on. Null when Cloudflare answered. */
    wanError: string | null
    /** Where a person goes to configure it — HTTPS; see the note in nix. */
    adminUrl: string
    /** What the router says it is. Null when it did not answer. */
    model: string | null
    hardware: string | null
    firmware: string | null
    /** ISO date the firmware was built. */
    built: string | null
    /** The product name, which the device never states. Declared in nix. */
    product: string
  }
  proxy: { rpm: number | null; routers: number | null; spark: number[] }
  /** Bytes per container over 24h, biggest mover first. */
  services: { name: string; in: number; out: number }[]
  dns: {
    queries: number | null
    /** Queries whose client was 127.0.0.1 — every container on the box. */
    fromBox: number | null
    topDomains: { label: string; value: number }[]
  }
}

type Hop = {
  id: string
  label: string
  up: boolean | null
  rttMs: number | null
  history: number[]
}

export async function loadGeneral(ctx: Ctx): Promise<GeneralData> {
  // The controller fills the speed test, the wire, the hops, the proxy's
  // rate and the per-service traffic (`network.general.current`,
  // `network.general.history`).
  const [overview, pihole, router, publishing, tunnel] = await Promise.all([
    // One number wanted out of it — the router count — and it is a call to a container on the same private bridge, so it costs
    // less than the prometheus query that would half-answer it.
    controllerInput('network.general.routers')
      ? null
      : getJson<{ http?: { routers?: { total?: number } } }>('http://traefik:8080/api/overview'),
    loadAsked(ctx),
    loadRouter(ctx),
    publishingFacts(),
    // Cloudflare's own view of the tunnel, for exactly one field. cloudflared
    // never learns the WAN address it is dialling out from, and neither does
    // anything else on this box behind NAT — the edge records the address the
    // connection arrived from, so this is the only vantage point on the box
    // that can answer "what is our public IP" truthfully. The controller's
    // Cloudflare reader fills both fields once it owns them
    // (`network.general.wan`): left empty, with no error to say.
    controllerInput('network.general.wan')
      ? { ok: true as const, value: {} as { result?: CfTunnel } }
      : getJsonResult<{ result?: CfTunnel }>(
          `https://api.cloudflare.com/client/v4/accounts/${ctx.env('CF_ACCOUNT_ID') ?? ''}/cfd_tunnel/${
            ctx.env('CF_TUNNEL_ID') ?? ''
          }`,
          { headers: { Authorization: `Bearer ${ctx.secret('CF_API_TOKEN')}` } },
        ),
  ])

  return {
    currentState: 'pending' as const,
    historyState: 'pending' as const,
    wire: {
      inMbps: null,
      outMbps: null,
      inHistory: [],
      outHistory: [],
      inDay: null,
      outDay: null,
      linkMbps: null,
    },
    line: {
      down: null,
      up: null,
      ping: null,
      // From the manifest, never derived from the key: the hostname a stack
      // publishes on is a nix fact, and guessing it produces a link that 404s
      // for every app whose name and hostname differ.
      url:
        publishing.webApps.myspeed === undefined
          ? null
          : `https://${publishing.webApps.myspeed.hostname}`,
      downHistory: [],
      upHistory: [],
      pingHistory: [],
    },
    hops: HOPS.map((h) => ({ ...h, up: null, rttMs: null, history: [] })),
    router: {
      ...router,
      gateway: (await gatewayIp()) ?? DASH_IP,
      lan: await lanIp(),
      wan: tunnel.ok ? (tunnel.value.result?.connections?.[0]?.origin_ip ?? null) : null,
      wanError: cfReadError(ctx, tunnel, CF_TUNNEL_READ),
      adminUrl: ctx.env('ROUTER_ADMIN_URL') ?? '',
    },
    proxy: { rpm: null, routers: overview?.http?.routers?.total ?? null, spark: [] },
    services: [],
    dns: pihole,
  }
}

/** Printed when nix did not bind an address, which would be a config fault. */
const DASH_IP = '—'

/**
 * What the router is, from the router.
 *
 * It serves no API — every configuration call sits behind an authenticated
 * session — but its login page carries a build stamp in a meta tag, and that
 * tag is served to anyone who asks:
 *
 *     <meta name="version" content="AXE75v1_1.10.5_2025-11-26T09:34:41.954Z">
 *
 * Model, hardware revision, firmware and the date it was built, from the
 * device itself. So the one fact on this page that would otherwise be typed
 * into nix and left to rot the next time the thing updates itself is derived
 * instead, and a firmware bump shows up here without anyone editing anything.
 *
 * Not fetched through the tunnel or a proxy — straight at the default route
 * over the LAN. A router that has stopped answering returns nulls, which the
 * board prints as such rather than as a stale reading.
 */
const ROUTER_STAMP = /name="version"\s+content="([^"_]+?)_([^"_]+)_([^"]+)"/

async function loadRouter(ctx: Ctx): Promise<{
  model: string | null
  hardware: string | null
  firmware: string | null
  built: string | null
  product: string
}> {
  const product = ctx.env('ROUTER_PRODUCT') ?? ''
  const blank = { model: null, hardware: null, firmware: null, built: null, product }

  const url = ctx.env('ROUTER_URL')
  // The controller reads the stamp through its host reader once it owns it.
  if (url === undefined || controllerInput('network.general.router')) return blank

  const html = await getText(`${url}/webpages/onboarding.html`)
  const m = html === null ? null : ROUTER_STAMP.exec(html)
  if (m === null) return blank

  // "AXE75v1" — the trailing vN is the hardware revision, and separating it
  // keeps the model comparable to the name on the box and on the support site.
  const rev = /^(.*?)(v\d+)$/.exec(m[1] ?? '')
  return {
    model: rev?.[1] ?? m[1] ?? null,
    hardware: rev?.[2] ?? null,
    firmware: m[2] ?? null,
    // Date only: the build's millisecond is not a fact anyone reads.
    built: (m[3] ?? '').slice(0, 10) || null,
    product,
  }
}

const HOPS = [
  { id: 'gateway', label: 'The router' },
  { id: 'internet', label: 'Past it' },
]

/** What the house looked up, and how much of it came from this box. */
async function loadAsked(ctx: Ctx): Promise<GeneralData['dns']> {
  const base = PIHOLE(ctx)
  // The controller reads either through its host reader once it owns it
  // (`network.general.domains`, `network.general.clients`).
  const ownDomains = controllerInput('network.general.domains')
  const ownClients = controllerInput('network.general.clients')
  const sid = ownDomains && ownClients ? null : await piholeSid(base)
  const h = sid === null ? {} : { headers: { sid } }

  const [domains, clients] = await Promise.all([
    ownDomains
      ? null
      : getJson<{ domains?: { domain?: string; count?: number }[]; total_queries?: number }>(
          `${base}/api/stats/top_domains?count=12`,
          h,
        ),
    ownClients
      ? null
      : getJson<{ clients?: { ip?: string; count?: number }[] }>(
          `${base}/api/stats/top_clients?count=20`,
          h,
        ),
  ])

  return {
    queries: domains?.total_queries ?? null,
    // Every container resolves through the host's stub, so pi-hole sees one
    // client for all of them. That number is the reason this panel cannot be
    // broken down per service, and printing it is more useful than pretending
    // the limitation is not there.
    fromBox: (clients?.clients ?? []).find((c) => c.ip === '127.0.0.1')?.count ?? null,
    topDomains: (domains?.domains ?? []).map((d) => ({
      label: d.domain ?? '?',
      value: d.count ?? 0,
    })),
  }
}
