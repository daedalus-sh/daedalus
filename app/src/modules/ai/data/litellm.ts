import type { CommitGap, VersionGap } from '../../../lib/dashboard/github'
import type { ImageFreshness } from '../../../lib/dashboard/images'

/** Requests, failures and tokens over some period. The gateway's one shape. */
type Volume = {
  requests: number
  failed: number
  tokens: number
}

/**
 * One virtual key, and everything the gateway knows about what it did.
 *
 * The caller is the interesting axis on this tab and the model is not: which
 * checkpoint a published name resolves to is a fact you configured and
 * already know (the Providers tab shows it). Who is
 * hammering the gateway, how slowly it is being answered, and whether it is
 * getting answers at all — none of that is knowable from anywhere else.
 */
type Caller = Volume & {
  name: string
  /** Mean end to end for this key. Null when nothing recent to measure. */
  latencyMs: number | null
  /** Published model names this key actually reached. */
  models: string[]
  /** The last day it made a request, `YYYY-MM-DD`. */
  last: string
  /** What the gateway priced these requests at, over the window. USD, as LiteLLM reports it. */
  spend: number
  /**
   * Whether a key by this name still exists on the gateway.
   *
   * The ledger is a record of what happened, and keys get rotated and deleted
   * — so a hash in it may name a credential that has since been revoked. That
   * is usually the whole explanation for a caller that starts succeeding and
   * then fails forever, and without this the row is an unanswerable hash.
   */
  live: boolean
  /** What this caller IS, for a hover. Null for an ordinary named key. */
  note: string | null
}

export type LitellmData = {
  metricsState?: 'pending' | 'available' | 'disabled' | 'unavailable'
  metricsAsOf?: number
  /** `https://<hostname>`, as the box publishes it; the admin UI is under `/ui`. */
  url: string
  /**
   * False on a box with no gateway bound (LITELLM_BASE_URL and
   * LITELLM_API_KEY). Everything below is then empty, and the view says so
   * instead of drawing a quiet fortnight.
   */
  configured: boolean
  version: string | null
  gap: VersionGap
  /** Whether the digest pin still matches the moving `main-stable` tag. */
  freshness: ImageFreshness | null
  /** Every day of the window, oldest first — including the ones with nothing. */
  daily: (Volume & {
    date: string
  })[]
  /** Null when the gateway has not served anything yet today. */
  today: Volume | null
  window: Volume & {
    days: number
  }
  /** True when the ledger had more rows than one page — see `PAGE_SIZE`. */
  partial: boolean
  inFlight: number | null
  /** Mean milliseconds the gateway itself adds on top of the model's time. */
  overheadMs: number | null
  /** What KIND of call, by endpoint — `/chat/completions` → `chat/completions`. */
  endpoints: {
    label: string
    value: number
  }[]
  /** Keys that got at least one answer, busiest first. */
  callers: Caller[]
  /**
   * Keys that never got one, as a count rather than a list.
   *
   * A key that fails authentication is a hash of a credential nobody here
   * holds, so naming eleven of them individually says nothing you can act on.
   * How many, how often and how recently is the whole actionable content.
   */
  rejected: {
    keys: number
    requests: number
    last: string | null
    live: number
  }
  /** Tools a model called back out through the gateway. */
  mcp: {
    server: string
    tool: string
    calls: number
    latencyMs: number | null
  }[]
  /** The MCP servers those tools belong to, with their totals. */
  mcpServers: {
    name: string
    calls: number
  }[]
  /** The containers standing beside the gateway — see `Neighbour`. */
  neighbours: Neighbour[]
}

/**
 * A container the gateway dials, with its own update state — see
 * `loadNeighbours` for why they are here and where each version comes from.
 *
 * `gap` and `build` are alternatives, not both: a project that cuts releases
 * gets the release list, one that ships a moving branch gets the commits since
 * its build. Which applies is a property of the upstream, not a choice.
 */
export type Neighbour = {
  container: string
  label: string
  /** What it is TO the gateway, completing "<label> — …". */
  role: string
  note: string
  repo: string
  /** What is running: a version, a short commit, or null if unknowable. */
  version: string | null
  gap: VersionGap | null
  build: CommitGap | null
}
