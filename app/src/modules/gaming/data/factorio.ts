import type { Ctx } from '../../../core/ctx'
import type { VersionUpdateStatus } from '../../../host/version-update'
import { wanHost } from './shared'

// The Factorio tab: the pinned version against Wube's, the game's own
// lifecycle and joins from its log, the devs' feed and the wiki's notes.
//
// ofsm does not manage the game version. It downloads exactly
// $FACTORIO_VERSION on every container start, so the string pinned in
// nix/modules/factorio/factorio.nix IS the running version — it reaches this file
// through daedalus's own env rather than being read back off the server, which
// has no unauthenticated endpoint to read it from anyway.
//
// Everything about what is CURRENT (Wube's stable and upgrade graph, the
// devs' feed, the wiki's notes, and the move worth offering) is the
// controller's feed reader's (`gaming.factorio.feeds`,
// agent/src/service/web/daily/inputs/vendors.rs): this leaves each field as a
// failed read gives it, and the fill replaces them.

export type FactorioData = {
  logState?: 'pending' | 'available' | 'disabled' | 'unavailable'
  logAsOf?: number
  metricsState?: 'pending' | 'available' | 'disabled' | 'unavailable'
  metricsAsOf?: number
  factorio: {
    /** Pinned in nix, downloaded on every container start — so, running. */
    installed: string | null
    stable: string | null
    /** Releases between `installed` and `stable`, oldest first. */
    behind: string[]
    /** How the game is reached, which is not through traefik. */
    connect: string
    port: number
    /** Where the manager lives. LAN only — deliberately not forwarded. */
    adminUrl: string
  }
  /**
   * What is live here and what is not, and why the split sits where it does.
   *
   * ofsm holds RCON entirely to itself — the interface is opened inside the
   * netns on a random port, nothing publishes it, and daedalus holds no ofsm
   * credential — so there is no live player COUNT without new nix-side wiring.
   * But the game states its own lifecycle in its log: ofsm prints one line
   * when it starts the server and one when it stops it, and Loki already has
   * both. That answers the question the tab's dot cannot — the dot reads the
   * manager's UI, which keeps answering happily while the game inside it is
   * shut down.
   */
  live: {
    /** container_up — the ofsm container, which outlives the game it runs. */
    containerUp: boolean | null
    /** The newest lifecycle line wins. null = none in the 30-day window. */
    game: 'running' | 'stopped' | null
    /** ms — when that line was logged. */
    since: number | null
  }
  /** Who came and went, newest first — same record Minecraft reads. */
  events: { at: number; who: string; kind: 'join' | 'leave' }[]
  /** The devs' feed — release posts and Friday Facts, newest first. */
  news: { title: string; url: string; date: string; kind: 'release' | 'fff' | 'post' }[]
  /**
   * Per-release notes, newest first. The releases between installed and
   * stable when there are any; otherwise the one that is running, so the
   * panel says what you last got rather than nothing.
   */
  changelog: {
    version: string
    date: string
    /** Where the full notes live: the wiki page section for that release. */
    url: string
    sections: { name: string; items: string[] }[]
    /** True when the section lists were cut to ten items. */
    truncated: boolean
  }[]
  /** Where the version can move: Wube's stable, when it is past the pin. */
  options: FactorioOption[]
  /** The version-update bridge, so a page opened mid-update joins the run. */
  versionStatus: VersionUpdateStatus
}

/** One version the server can move to. */
export type FactorioOption = { version: string }

const PORT = 34197

export async function loadFactorio(ctx: Ctx): Promise<FactorioData> {
  const installed = ctx.env('FACTORIO_VERSION') ?? null
  const { readVersionUpdateStatus } = await import('../../../host/version-update')
  // The container's liveness and the game's own lines (state, joins, leaves)
  // are the controller's to fill (`gaming.factorio.metrics`, `gaming.activity.loki`).
  const versionStatus = await readVersionUpdateStatus(ctx)
  return {
    logState: 'pending' as const,
    metricsState: 'pending' as const,
    factorio: {
      installed,
      stable: null,
      behind: [],
      // NOT the admin hostname: the game speaks its own UDP protocol straight
      // to the router-forwarded port and never touches traefik. The DDNS name
      // tracks this house's WAN address AND is short-circuited to the LAN
      // address by pi-hole, so this one string is what every player types,
      // wherever they are sitting.
      connect: `${await wanHost()}:${String(PORT)}`,
      port: PORT,
      adminUrl: ctx.hosts.base('factorio-admin'),
    },
    live: {
      containerUp: null,
      game: null,
      since: null,
    },
    events: [],
    news: [],
    changelog: [],
    options: [],
    versionStatus,
  }
}
