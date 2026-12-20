import { controllerFills, controllerInput } from '../../../core/bridge'
import type { Ctx } from '../../../core/ctx'
import { clientHost, idpClients, type PocketClient } from '../../../core/identity/pocket-id'
import { EMPTY_GAP, type VersionGap } from '../../../lib/dashboard/github'
import { getJson } from '../../../lib/http'
import { DAYS, type TraefikRouter } from './shared'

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
 * One borrow remains: the routing table asks Pocket ID for its client list
 * (`core/identity/pocket-id.ts`), because that list is the
 * only thing that distinguishes a router with no middleware in front of it
 * from an open door — an app doing its own OIDC has a registration, and an
 * unprotected one does not. One request, for one column.
 */
export async function loadProxy(ctx: Ctx): Promise<TraefikData> {
  // The controller builds the routing table once it owns it
  // (`network.proxy.routes`): neither the routers nor the clients are read here.
  const clients = controllerInput('network.proxy.routes') ? Promise.resolve([]) : idpClients(ctx)
  return loadTraefik(clients, `${ctx.hosts.base('traefik-dashboard')}/dashboard/`)
}

/**
 * traefik, from its own API; the controller fills its numbers.
 *
 * The API is the only source for the routing table — the configuration
 * traefik actually built, as opposed to the one the flake asked for — and it
 * is reachable because daedalus shares a private bridge with traefik.
 */
async function loadTraefik(
  clientsP: Promise<PocketClient[]>,
  dashboardUrl: string,
): Promise<TraefikData> {
  const api = 'http://traefik:8080/api'
  // The controller reads the version and the overview, and fills what
  // they give (`network.proxy.traefik`).
  const own = controllerInput('network.proxy.traefik')

  const [version, overview, routers, clients] = await Promise.all([
    own
      ? null
      : getJson<{ Version?: string; Codename?: string; startDate?: string }>(`${api}/version`),
    own
      ? null
      : getJson<{
          http?: Record<string, { total?: number; errors?: number }>
          tcp?: Record<string, { errors?: number }>
        }>(`${api}/overview`),
    controllerInput('network.proxy.routes')
      ? null
      : getJson<TraefikRouter[]>(`${api}/http/routers`),
    clientsP,
  ])

  const nativeHosts = new Set(clients.map(clientHost).filter((h): h is string => h !== null))

  const version3 = version?.Version ?? null
  const http = overview?.http ?? {}
  const errors = ['routers', 'services', 'middlewares'].reduce(
    (n, k) => n + (http[k]?.errors ?? 0),
    0,
  )
  // The controller fills the traffic, the certificates and the request
  // counts per route (`network.proxy.summary`, `network.proxy.daily`); the
  // routers' names are what it joins those counts on.
  const routerNames = new Map<string, string[]>()
  const routes = buildRoutes(routers ?? [], new Map(), nativeHosts, routerNames)

  return {
    dashboardUrl,
    version: version3,
    codename: version?.Codename ?? null,
    // The release gap is the controller's (`network.proxy.traefik`): empty here.
    gap: EMPTY_GAP,
    upSeconds:
      version?.startDate === undefined ? null : (Date.now() - Date.parse(version.startDate)) / 1000,
    counts: {
      routers: http.routers?.total ?? null,
      services: http.services?.total ?? null,
      middlewares: http.middlewares?.total ?? null,
      errors,
    },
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
    routes,
    ...controllerFills({ routerNames: routes.map((r) => routerNames.get(r.host) ?? []) }),
    windowDays: DAYS,
    certs: [],
    tls: [],
  }
}

/**
 * The routing table, one row per published hostname.
 *
 * Per HOSTNAME rather than per router, because a name published both on the
 * LAN and through the tunnel is two routers for one thing — and the pair is
 * what the reader wants to see, since "reachable from outside" is a property
 * of the name rather than of either router.
 *
 * The protection is read from what traefik actually built. A forward-auth
 * middleware is unambiguous: nothing reaches the app without passing the IdP.
 * Absent one, a Pocket ID client for the same hostname means the app does its
 * own OIDC, which the gateway cannot see and does not enforce. Everything else
 * is `app` — deliberately not called "open", because Jellyfin has its own
 * login and this page has no way to know that. What it CAN say is
 * that the gateway is not the thing checking.
 */
function buildRoutes(
  routers: TraefikRouter[],
  perRouter: Map<string, number>,
  nativeHosts: Set<string>,
  routerNames?: Map<string, string[]>,
): RouteRow[] {
  const rows = new Map<string, RouteRow>()

  for (const r of routers) {
    // Only the first Host() of a rule is read. Routers without one (traefik's
    // own api@internal, ping) are real but not published names, so they drop
    // out here.
    const host = /Host\(`([^`]+)`\)/.exec(r.rule ?? '')?.[1]
    if (host === undefined) continue

    const oidc = (r.middlewares ?? []).find((m) => /^oidc-/.test(m))
    const row = rows.get(host) ?? {
      host,
      remote: false,
      protection: nativeHosts.has(host) ? ('client' as const) : ('app' as const),
      via: null,
      requests: null,
      disabled: false,
    }

    row.remote ||= (r.entryPoints ?? []).includes('cfweb')
    if (routerNames && r.name) {
      const names = routerNames.get(host) ?? []
      names.push(r.name)
      routerNames.set(host, names)
    }
    const seen = perRouter.get(r.name ?? '')
    if (seen !== undefined) row.requests = (row.requests ?? 0) + seen
    row.disabled ||= r.status !== undefined && r.status !== 'enabled'
    if (oidc !== undefined) {
      row.protection = 'gate'
      // Drop the provider suffix: the reader wants the middleware's name, not
      // traefik's qualified one.
      row.via = oidc.replace(/@file$/, '')
    }
    rows.set(host, row)
  }

  const order: Record<Protection, number> = { app: 0, gate: 1, client: 2 }
  return [...rows.values()].sort(
    (a, b) => order[a.protection] - order[b.protection] || a.host.localeCompare(b.host),
  )
}
