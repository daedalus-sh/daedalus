import type { Ctx } from '../../../core/ctx'
import { publishingFacts } from '../../../host/contract/domains/publishing'
import { gatewayIp, lanIp } from './shared'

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
  // `network.general.history`), and every service read this tab makes: the
  // router count (`network.general.routers`), the router's own stamp
  // (`network.general.router`), the WAN address from Cloudflare's view of the
  // tunnel (`network.general.wan`) and pi-hole's top lookups
  // (`network.general.domains`, `network.general.clients`). 6.1.6 removed the
  // app's own reads: each field is left at its failed-read value.
  const publishing = await publishingFacts()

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
      model: null,
      hardware: null,
      firmware: null,
      built: null,
      product: ctx.env('ROUTER_PRODUCT') ?? '',
      gateway: (await gatewayIp()) ?? DASH_IP,
      lan: await lanIp(),
      wan: null,
      wanError: null,
      adminUrl: ctx.env('ROUTER_ADMIN_URL') ?? '',
    },
    proxy: { rpm: null, routers: null, spark: [] },
    services: [],
    dns: { queries: null, fromBox: null, topDomains: [] },
  }
}

/** Printed when nix did not bind an address, which would be a config fault. */
const DASH_IP = '—'

const HOPS = [
  { id: 'gateway', label: 'The router' },
  { id: 'internet', label: 'Past it' },
]
