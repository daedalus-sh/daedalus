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
  proxy: {
    rpm: number | null
    routers: number | null
    spark: number[]
  }
  /** Bytes per container over 24h, biggest mover first. */
  services: {
    name: string
    in: number
    out: number
  }[]
  dns: {
    queries: number | null
    /** Queries whose client was 127.0.0.1 — every container on the box. */
    fromBox: number | null
    topDomains: {
      label: string
      value: number
    }[]
  }
}

type Hop = {
  id: string
  label: string
  up: boolean | null
  rttMs: number | null
  history: number[]
}
