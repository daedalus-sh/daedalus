import { controllerFills } from '../../../core/bridge'
import type { Ctx } from '../../../core/ctx'
import {
  type CommitGap,
  EMPTY_COMMITS,
  EMPTY_GAP,
  type VersionGap,
} from '../../../lib/dashboard/github'
import { type ImageFreshness, imageFreshness } from '../../../lib/dashboard/images'
import { localDay } from '../../../lib/format'
import { DAYS } from './shared'

/** Requests, failures and tokens over some period. The gateway's one shape. */
type Volume = { requests: number; failed: number; tokens: number }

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
  daily: (Volume & { date: string })[]
  /** Null when the gateway has not served anything yet today. */
  today: Volume | null
  window: Volume & { days: number }
  /** True when the ledger had more rows than one page — see `PAGE_SIZE`. */
  partial: boolean
  inFlight: number | null
  /** Mean milliseconds the gateway itself adds on top of the model's time. */
  overheadMs: number | null
  /** What KIND of call, by endpoint — `/chat/completions` → `chat/completions`. */
  endpoints: { label: string; value: number }[]
  /** Keys that got at least one answer, busiest first. */
  callers: Caller[]
  /**
   * Keys that never got one, as a count rather than a list.
   *
   * A key that fails authentication is a hash of a credential nobody here
   * holds, so naming eleven of them individually says nothing you can act on.
   * How many, how often and how recently is the whole actionable content.
   */
  rejected: { keys: number; requests: number; last: string | null; live: number }
  /** Tools a model called back out through the gateway. */
  mcp: { server: string; tool: string; calls: number; latencyMs: number | null }[]
  /** The MCP servers those tools belong to, with their totals. */
  mcpServers: { name: string; calls: number }[]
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

// ── LiteLLM ────────────────────────────────────────────────────────────────

/**
 * The tab as an unanswered gateway leaves it. The ledger, the key list and
 * the version are the controller's (`ai.gateway.ledger` on this tab,
 * `ai.hermes-agent.gateway` for Hermes Agent's card, both through the modules
 * reader with the gateway's own key): it fills each field this leaves, the
 * notes on the gateway's own two keys included. 6.1.6 removed the app's reads.
 * The window's days, the image's freshness and the neighbours stay here.
 */
export async function loadLitellm(ctx: Ctx): Promise<LitellmData> {
  const url = ctx.hosts.base('litellm')
  if (ctx.gateway === null) return notConfigured(url)

  // Every day in the window, oldest first: the chart's x axis. The box's
  // days, not UTC's, as the fill counts them.
  const daily = Array.from({ length: DAYS }, (_, i) => ({
    date: localDay(Date.now() - (DAYS - 1 - i) * 86400_000),
    requests: 0,
    failed: 0,
    tokens: 0,
  }))
  // The pin is a digest on the moving `main-stable`: whether the channel has
  // moved on from it is the registry's to say.
  const freshness = await imageFreshness('litellm')

  return {
    url,
    configured: true,
    // Private response only: the metrics join, which the ledger fill
    // replaces with its own callers' links.
    ...controllerFills({ metricsState: 'pending', callerLinks: [] }),
    version: null,
    gap: EMPTY_GAP,
    freshness,
    daily,
    today: daily[daily.length - 1] ?? null,
    window: { requests: 0, failed: 0, tokens: 0, days: daily.length },
    partial: false,
    inFlight: null,
    overheadMs: null,
    endpoints: [],
    callers: [],
    rejected: { keys: 0, requests: 0, last: null, live: 0 },
    mcp: [],
    mcpServers: [],
    neighbours: loadNeighbours(),
  }
}

/**
 * The tab on a box with no gateway. No request is made, to the gateway or on
 * its behalf: the neighbours are the gateway's, and a release gap for a
 * service that is not installed is noise.
 */
function notConfigured(url: string): LitellmData {
  return {
    url,
    configured: false,
    version: null,
    gap: EMPTY_GAP,
    freshness: null,
    daily: [],
    today: null,
    window: { requests: 0, failed: 0, tokens: 0, days: 0 },
    partial: false,
    inFlight: null,
    overheadMs: null,
    endpoints: [],
    callers: [],
    rejected: { keys: 0, requests: 0, last: null, live: 0 },
    mcp: [],
    mcpServers: [],
    neighbours: [],
  }
}

/**
 * The container the gateway dials that no other page fronts, and whether it is
 * behind. (The pgvector connector, when the box runs one, is its module's own
 * section of this tab.)
 *
 * It has no tab of its own, and every image on this box is pinned (oci-
 * containers runs `--pull missing`), so without this it could drift a year
 * behind with nothing on the dashboard saying so. (The MCP servers the gateway
 * proxies for health and the pantry are on Health's tabs, not here.)
 *
 * Its version is read from where it actually exists: SearXNG has no releases,
 * no tags, a rolling build, and it prints `SearXNG 2026.7.30-afdfd8161` in its
 * startup banner, whose suffix is the commit. Read back out of Loki.
 */
function loadNeighbours(): Neighbour[] {
  // SearXNG's version is its startup banner, `SearXNG 2026.7.30-afdfd8161`,
  // read out of Loki by the controller, which also counts the commits since
  // the suffix (`ai.gateway.searxng.loki`): both stay as a failed read leaves
  // them until it fills them.
  return [
    {
      container: 'searxng',
      label: 'SearXNG',
      role: 'the web search the gateway offers',
      note: 'Registered as the `searxng` search tool, so a model asking to search the web is asking this. It answers on the shared websearch bridge and never talks to a caller directly.',
      repo: 'searxng/searxng',
      version: null,
      gap: null,
      build: EMPTY_COMMITS,
    },
  ]
}
