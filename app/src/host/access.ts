import type { AccessWindow } from '../lib/access-window'

// Who is reaching an app from the internet: the App › Access tab.
//
// The controller reads it (`app.access.loki`, agent/queries/src/loki/access.rs)
// from traefik's JSON access log in Loki, filtered to the `cfweb` entrypoint —
// the Cloudflare tunnel, the only place a client's address and country survive
// (LAN requests reach traefik through rootlessport, every one from a podman
// bridge address). An app that is not `stage = "live"` has no tunnel traffic,
// and its answer stays `noAccess`. This file keeps the shape both sides share.

type CountRow = { key: string; count: number }
type CountryRow = { code: string; name: string; flag: string; count: number }
type ClientRow = { ip: string; code: string; flag: string; count: number }
type PathRow = { path: string; status: string; count: number }
type RejectRow = {
  ts: string
  /** `ts` formatted here, where the box's clock and timezone are — see logTime. */
  at: string
  status: string
  method: string
  path: string
  ip: string
  code: string
  flag: string
  agent: string
}

export type AppAccess = {
  /** False when Loki could not be reached; distinct from "no traffic". */
  available: boolean
  window: AccessWindow
  total: number
  rejected: number
  clients: number
  countries: number
  /**
   * True when the window holds more requests than one fetch can return, so the
   * breakdowns describe the most recent `sampled` of them. `total` and
   * `rejected` stay exact — they come from a counting query in that case.
   */
  truncated: boolean
  sampled: number
  /** Requests per bucket across the window, for a sparkline. */
  series: number[]
  byCountry: CountryRow[]
  /** Every country in the window, uncapped, for the map. */
  geo: { code: string; count: number }[]
  byClient: ClientRow[]
  byPath: PathRow[]
  byAgent: CountRow[]
  recentRejects: RejectRow[]
}

export function noAccess(window: AccessWindow): AppAccess {
  return {
    available: false,
    window,
    total: 0,
    rejected: 0,
    clients: 0,
    countries: 0,
    truncated: false,
    sampled: 0,
    series: [],
    byCountry: [],
    geo: [],
    byClient: [],
    byPath: [],
    byAgent: [],
    recentRejects: [],
  }
}
