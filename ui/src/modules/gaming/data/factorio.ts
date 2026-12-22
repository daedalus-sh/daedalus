import type { VersionUpdateStatus } from '../../../host/update-status'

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
  events: {
    at: number
    who: string
    kind: 'join' | 'leave'
  }[]
  /** The devs' feed — release posts and Friday Facts, newest first. */
  news: {
    title: string
    url: string
    date: string
    kind: 'release' | 'fff' | 'post'
  }[]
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
    sections: {
      name: string
      items: string[]
    }[]
    /** True when the section lists were cut to ten items. */
    truncated: boolean
  }[]
  /** Where the version can move: Wube's stable, when it is past the pin. */
  options: FactorioOption[]
  /** The version-update bridge, so a page opened mid-update joins the run. */
  versionStatus: VersionUpdateStatus
}

/** One version the server can move to. */
export type FactorioOption = {
  version: string
}
