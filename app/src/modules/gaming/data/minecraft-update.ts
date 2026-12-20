import type { Release } from '../../../components/release-notes'
import type { CommitGap } from '../../../lib/dashboard/github'

// What moving the Minecraft server's version would mean, and where it can go.
//
// Three vendors, three questions:
//
//   Mojang      what game the clients are on. A Java client joins only a
//               server of its own release, so Mojang moving past the pin is
//               the fact that locks people out — the warning on the page.
//               Its launcher feed carries each release's notes as HTML.
//   Paper       what this server CAN run. Paper follows Mojang by days or
//               weeks, and publishes each build on a channel: ALPHA and BETA
//               before STABLE. A pre-release build is offered, because a
//               server nobody can join is its own failure, but only behind a
//               typed confirmation (view/minecraft-update.tsx) — Paper's own
//               warning is that those can damage a world, and a version bump
//               converts the world for good.
//   the host    whether an update is running (host/version-update.ts, read
//               by minecraft.ts beside this).
//
// Mojang's and Paper's answers are the controller's feed reader's
// (`gaming.minecraft.feeds`, agent/src/service/web/daily/inputs/vendors.rs):
// the tab leaves NO_UPDATE, which its fill replaces.

/** One place the page can move the server to. */
export type VersionOption = {
  version: string
  build: string
  channel: string
  /** Built on, `YYYY-MM-DD`. */
  date: string
  /** Anything short of STABLE/RECOMMENDED — the typed-confirmation kind. */
  preRelease: boolean
  /** A newer game than the pin, which converts the world one way. */
  newGame: boolean
}

export type MinecraftUpdate = {
  /** Mojang's newest release is past the pinned version. */
  mojangAhead: boolean
  /** What Paper has for Mojang's newest release, when that is past the pin. */
  paperForLatest: { stable: string | null; newest: { build: string; channel: string } | null }
  /** Newest first: the recommended move, then the rest. Empty = nowhere to go. */
  options: VersionOption[]
  /** Mojang's notes for the releases after the pin up to its newest — at most four, newest first. */
  notes: Release[]
  /**
   * The newest fifteen commits across Paper's builds for the newest game past
   * the pin, as the Changelog board takes them. Empty when no newer game has
   * a build.
   */
  commits: CommitGap
}

/** What the tab leaves for the controller's fill: no move, no notes. */
export const NO_UPDATE: MinecraftUpdate = {
  mojangAhead: false,
  paperForLatest: { stable: null, newest: null },
  options: [],
  notes: [],
  commits: { running: null, builtOn: null, behind: [], note: null },
}
