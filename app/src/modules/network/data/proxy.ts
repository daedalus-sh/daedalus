import { controllerFills } from '../../../core/bridge'
import type { Ctx } from '../../../core/ctx'
import { EMPTY_GAP, type VersionGap } from '../../../lib/dashboard/github'
import { DAYS } from './shared'

// ── The proxy ────────────────────────────────────────

/** How a published hostname is protected, from the GATEWAY's point of view. */
export type Protection =
  /** traefik forward-auths it — nothing reaches the app unauthenticated. */
  | 'gate'
  /** The app authenticates against the IdP itself; traefik just routes. */
  | 'client'
  /** Neither. Whatever the app does about a login is the app's business. */
  | 'app'

type RouteRow = {
  host: string
  /** Also answered through the Cloudflare tunnel, i.e. from off-LAN. */
  remote: boolean
  protection: Protection
  /** The forward-auth middleware doing the gating, when one is. */
  via: string | null
  /**
   * Requests across every router on this host, over the window.
   *
   * Null rather than zero when prometheus has no series for the router at all,
   * which is a different claim — the traefik dashboard's own router carries no
   * request labels, and printing "0" beside it says nobody has opened it.
   */
  requests: number | null
  /** A router traefik parsed but refused to enable. */
  disabled: boolean
}

export type TraefikData = {
  /** The dashboard, on the hostname the box publishes it at (`traefik-dashboard`). */
  dashboardUrl: string
  /** What the process reports, not what the flake pinned — see /api/version. */
  version: string | null
  codename: string | null
  gap: VersionGap
  /**
   * How long the process has been up, in seconds.
   *
   * Seconds rather than the instant it started, and that is a hydration
   * decision rather than a formatting one: a duration rendered from
   * `Date.now()` in the browser disagrees with the one the server rendered,
   * and React tears the tree down over it. A number is the same on both sides.
   */
  upSeconds: number | null
  counts: {
    routers: number | null
    services: number | null
    middlewares: number | null
    /** Routers + services + middlewares traefik could not build. */
    errors: number
  }
  /** How long ago the config was last read successfully, and how often. */
  config: { reloadedAgo: number | null; reloads: number | null }
  traffic: {
    rpm: number | null
    open: number | null
    /** Requests over the window, per entrypoint — LAN against the tunnel. */
    byEntrypoint: { label: string; value: number }[]
    byService: { label: string; value: number }[]
    byCode: { label: string; value: number }[]
    daily: { date: string; requests: number | null }[]
    summaryState?: 'pending' | 'available' | 'unavailable' | 'disabled'
    dailyState?: 'pending' | 'available' | 'unavailable' | 'disabled'
    /** Backend p95 over the last hour, in ms. Mostly the APP, not the proxy. */
    p95Ms: number | null
  }
  routes: RouteRow[]
  /** How far back `daily`, `byEntrypoint` and each route's count reach. */
  windowDays: number
  /**
   * Every certificate in the store, with days left and how much it is for.
   *
   * `covers` is the join this tab exists to make: a certificate is only worth
   * renewing if some published hostname matches it, and traefik will renew one
   * forever whether or not anything does. Counted against the routing table on
   * the same page, so a zero here is a certificate nothing serves.
   */
  certs: { cn: string; sans: string[]; days: number; covers: number }[]
  /** Share of requests per negotiated TLS version, since traefik started. */
  tls: { version: string; share: number }[]
}

/**
 * traefik, and only traefik — Pocket ID's own page is Home › Sign-in.
 *
 * Every read is the controller's: the version and the overview
 * (`network.proxy.traefik`), the routing table joined with Pocket ID's client
 * list (`network.proxy.routes`), and the traffic, certificates and request
 * counts (`network.proxy.summary`, `network.proxy.daily`). Each field starts at
 * the value a failed read leaves; 6.1.6 removed the app's own reads.
 */
export async function loadProxy(ctx: Ctx): Promise<TraefikData> {
  return {
    dashboardUrl: `${ctx.hosts.base('traefik-dashboard')}/dashboard/`,
    version: null,
    codename: null,
    // The release gap is the controller's (`network.proxy.traefik`): empty here.
    gap: EMPTY_GAP,
    upSeconds: null,
    counts: { routers: null, services: null, middlewares: null, errors: 0 },
    config: { reloadedAgo: null, reloads: null },
    traffic: {
      rpm: null,
      open: null,
      byEntrypoint: [],
      byService: [],
      byCode: [],
      summaryState: 'pending' as const,
      dailyState: 'pending' as const,
      daily: [],
      p95Ms: null,
    },
    routes: [],
    // The routers' names, one list per route, that the controller joins its
    // request counts on: none until it fills the routes.
    ...controllerFills({ routerNames: [] }),
    windowDays: DAYS,
    certs: [],
    tls: [],
  }
}
