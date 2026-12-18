import { controllerFills, controllerInput } from '../../../core/bridge'
import type { Ctx } from '../../../core/ctx'
import { feedGap } from '../../../lib/dashboard/feed-gap'
import { EMPTY_GAP, type VersionGap } from '../../../lib/dashboard/github'
import { localDay } from '../../../lib/format'

/**
 * Network › Intercept: the box's own man-in-the-middle.
 *
 * Containers attached to it (`fleet.intercept.tenants`) send their outbound
 * HTTP(S) through a mitmproxy whose addon records each request's metadata —
 * never a header or a body — and, by rule, can answer a request itself instead
 * of the upstream. Three sources, each knowing what the others cannot:
 *
 *   - nix (env): the version, where the addon's API is, and the tenants it
 *     declared, so the tab still lists them with the proxy down;
 *   - the addon's `/api/state`: the rules, the CA, and the last requests it
 *     holds in memory (a restart empties it; the logs keep the history);
 *   - Prometheus: the counters over 24 hours, which survive a restart, and
 *     whether each tenant's container is up.
 */

/** One finished request, as the addon records it. */
export type InterceptFlow = {
  t: number
  tenant: string
  method: string
  scheme: string
  host: string
  /** Query values whose names look secret are already `[redacted]`. */
  path: string
  status: number | null
  /** `passthrough` (went upstream), `mocked` (a rule answered or changed it), `refused`, `error`, `tls-failed`. */
  outcome: string
  /** The rule that claimed it (`rules/<id>.py`), when one did. */
  rule?: string | null
  ms: number | null
  reqBytes: number
  respBytes: number
  error: string | null
}

/** One rules/<id>.py: `match` is its file, `action` its docstring's first line. */
export type InterceptRule = { id: string; match: string; action: string; hits?: number }

export type InterceptTenant = {
  name: string
  note: string
  /** Declared by nix. A tenant seen but not declared is a container that found the proxy itself. */
  declared: boolean
  up: boolean | null
  flows: number
  errors: number
  lastSeen: number | null
  avgMs: number | null
  sent: number
  received: number
}

export type InterceptData = {
  version: string | null
  gap: VersionGap
  /** Whether the addon's API answered. False is a proxy down — or starting. */
  reachable: boolean
  startedAt: number | null
  rules: InterceptRule[]
  tenants: InterceptTenant[]
  hosts: { host: string; flows: number }[]
  ca: { subject: string; fingerprint: string; notBefore: number; notAfter: number } | null
  /**
   * The CA's expiry as the page prints it, formatted here: the date in the
   * box's timezone and the days left read two clocks, and a render doing it
   * would disagree with its own hydration.
   */
  caExpires: string | null
  /** The first hourly column's day, `MM-DD`, for the axis; same reason. */
  firstDay: string | null
  recent: InterceptFlow[]
  /** Requests per hour over the last day, and how many of them did not pass cleanly. */
  hourly: { t: number; flows: number; failed: number }[]
  day: { flows: number | null; failed: number | null }
}

type State = {
  version?: string
  startedAt?: number
  rules?: InterceptRule[]
  tenants?: Record<
    string,
    Omit<InterceptTenant, 'name' | 'up'> & { declared: boolean; note: string }
  >
  hosts?: { host: string; flows: number }[]
  ca?: InterceptData['ca']
  recent?: InterceptFlow[]
}

export async function loadIntercept(ctx: Ctx): Promise<InterceptData> {
  const version = ctx.env('INTERCEPT_VERSION') ?? null
  const api = ctx.env('INTERCEPT_API')
  const declared = parseTenants(ctx.env('INTERCEPT_TENANTS'))

  // The controller fills the flows, the failures and each tenant's liveness
  // (`network.intercept.metrics`).
  // Once the controller owns the addon's state (`network.intercept.state`) it
  // reads it and merges the tenants itself.
  const [state, gap] = await Promise.all([
    api === undefined || controllerInput('network.intercept.state')
      ? null
      : ctx.http.getJson<State>(`${api}/api/state`),
    // The release gap is the controller's feed reader's at `rust`
    // (`network.intercept.feeds`, lib/dashboard/feed-gap.ts).
    version === null
      ? EMPTY_GAP
      : feedGap('network.intercept.feeds', 'mitmproxy/mitmproxy', version),
  ])

  const seen = state?.tenants ?? {}
  const names = [...new Set([...Object.keys(declared), ...Object.keys(seen)])].sort()
  const tenants = names.map((name): InterceptTenant => {
    const s = seen[name]
    return {
      name,
      note: declared[name] ?? s?.note ?? '',
      declared: name in declared,
      up: null,
      flows: s?.flows ?? 0,
      errors: s?.errors ?? 0,
      lastSeen: s?.lastSeen ?? null,
      avgMs: s?.avgMs ?? null,
      sent: s?.sent ?? 0,
      received: s?.received ?? 0,
    }
  })

  return {
    version,
    gap,
    ...controllerFills({ metricsState: 'pending' }),
    reachable: state !== null,
    startedAt: state?.startedAt ?? null,
    rules: state?.rules ?? [],
    tenants,
    hosts: state?.hosts ?? [],
    ca: state?.ca ?? null,
    caExpires:
      state?.ca == null
        ? null
        : `${localDay(state.ca.notAfter * 1000)} (${String(Math.round((state.ca.notAfter * 1000 - Date.now()) / 86400_000))} days)`,
    firstDay: null,
    recent: (state?.recent ?? []).slice(0, 150),
    hourly: [],
    day: { flows: null, failed: null },
  }
}

/** `{"ryot":"why"}` from nix; anything else reads as no tenants. */
function parseTenants(raw: string | undefined): Record<string, string> {
  if (raw === undefined) return {}
  try {
    const v: unknown = JSON.parse(raw)
    if (typeof v !== 'object' || v === null) return {}
    return Object.fromEntries(
      Object.entries(v).filter((e): e is [string, string] => typeof e[1] === 'string'),
    )
  } catch {
    return {}
  }
}
