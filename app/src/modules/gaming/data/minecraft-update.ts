import type { Release } from '../../../components/release-notes'
import type { CommitGap } from '../../../lib/dashboard/github'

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
  paperForLatest: {
    stable: string | null
    newest: {
      build: string
      channel: string
    } | null
  }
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
