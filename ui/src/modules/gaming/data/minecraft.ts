import type { ImageUpdateStatus, VersionUpdateStatus } from '../../../host/update-status'
import type { CommitGap } from '../../../lib/dashboard/github'
import type { UpdateRow } from '../../../lib/dashboard/update-rows'
import type { MinecraftUpdate } from './minecraft-update'

export type MinecraftData = {
  logState?: 'pending' | 'available' | 'disabled' | 'unavailable'
  logAsOf?: number
  metricsState?:
    | 'pending'
    | {
        current: 'available' | 'disabled' | 'unavailable'
        history: 'available' | 'disabled' | 'unavailable'
      }
  metricsAsOf?: number
  minecraft: {
    /** Pinned in nix, downloaded on every container start — so, running. */
    version: string | null
    build: string | null
    /**
     * What the server itself said in the ping handshake. Read separately from
     * the pin on purpose: the two disagreeing is the shape of a container that
     * never restarted after the version was bumped.
     */
    reported: string | null
    /** Mojang's newest release, whatever this box is on. */
    latestVersion: string | null
    /** Answered the ping. Null when prometheus has no sample at all. */
    healthy: boolean | null
    players: number | null
    maxPlayers: number | null
    /** Status-ping round trip, seconds. */
    ping: number | null
    /** Players online over the last day, for a sparkline. */
    online: number[]
    /** The one address that works from anywhere. */
    connect: string
  }
  /** Paper builds newer than the pinned one, as commits. */
  builds: CommitGap
  /** Who came and went, newest first. */
  events: {
    at: number
    who: string
    kind: 'join' | 'leave'
  }[]
  /**
   * Who may join: site.json `modules.players.minecraft`, committed and as the
   * next Apply would write it, one row per account in either. `state` is
   * where the row stands against the committed file; `opPending` is an op
   * change the Apply has not made yet.
   */
  roster: {
    name: string
    uuid: string
    op: boolean
    state: 'applied' | 'adding' | 'removing'
    opPending: boolean
    /** Mojang's name for the uuid now, when it is not the one on the list. */
    renamed: string | null
    model: 'slim' | 'classic' | null
    cape: boolean
    head: string | null
    /** ms — the newest join in the last 30 days, else null. */
    lastSeen: number | null
  }[]
  /** Where the game version can go, and what Mojang shipped since (data/minecraft-update.ts). */
  update: MinecraftUpdate
  /** The version-update bridge, so a page opened mid-update joins the run. */
  versionStatus: VersionUpdateStatus
  /** The stack's two containers as update decisions — the server image and its exporter. */
  images: UpdateRow[]
  imageStatus: ImageUpdateStatus
}
