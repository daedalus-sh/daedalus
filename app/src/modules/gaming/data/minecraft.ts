import type { Ctx } from '../../../core/ctx'
import type { ImageUpdateStatus } from '../../../host/image-update'
import type { VersionUpdateStatus } from '../../../host/version-update'
import type { CommitGap } from '../../../lib/dashboard/github'
import type { UpdateRow } from '../../../lib/dashboard/update-rows'
import { type MinecraftUpdate, NO_UPDATE } from './minecraft-update'
import { wanHost } from './shared'

// The Minecraft tab: the Paper server — live from the server-list ping, what a
// re-pull would bring, who may join and who came, and the update decisions.
//
// Three sources, and which one answers which question is the whole design:
//
//   prometheus   what is true right now — mc-monitor speaks the server-list
//                ping, so `healthy` means the game answered, not that a
//                container exists. A wedged JVM reads as down here and as up
//                everywhere else.
//   fill.papermc what a re-pull would bring. Paper publishes its builds with
//                the commits in each one, which IS a changelog — and the
//                commits carry SHAs, so every line links to the real commit
//                rather than to a page invented from a build number.
//   launchermeta whether Mojang has moved past the pinned version at all.
//                Being builds behind Paper is routine; being behind on the
//                game is what stops clients joining.
//
// The pinned strings (MINECRAFT_VERSION, MINECRAFT_PAPER_BUILD in daedalus's
// env) are the ones the image downloads on every start — so, as with
// Factorio, the pin is the running version rather than a record of it.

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
  events: { at: number; who: string; kind: 'join' | 'leave' }[]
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

/** The containers this tab answers for, image-wise. */
const MINECRAFT_CONTAINERS = ['minecraft', 'minecraft-monitor'] as const

const MC_PORT = 25565

export async function loadMinecraft(ctx: Ctx): Promise<MinecraftData> {
  const version = ctx.env('MINECRAFT_VERSION') ?? null
  const build = ctx.env('MINECRAFT_PAPER_BUILD') ?? null
  // The controller reads Mojang's and Paper's feeds (`gaming.minecraft.feeds`):
  // the newest release, Paper's builds and the update are left as a failed
  // read gives them, which its fill replaces.
  const { readVersionUpdateStatus } = await import('../../../host/version-update')
  const { readImageUpdateStatus } = await import('../../../host/image-update')
  const { updateRows } = await import('../../../lib/dashboard/update-rows')
  // mc-monitor's figures (health, players, ping, the reported version, the
  // day's player count) and the log's joins and leaves are the controller's to
  // fill (`gaming.minecraft.metrics`, `gaming.activity.loki`).
  const latestVersion = null
  const builds = unreachedBuilds(version, build)
  const update = NO_UPDATE
  const [roster, versionStatus, images, imageStatus] = await Promise.all([
    minecraftRoster(ctx),
    readVersionUpdateStatus(ctx),
    updateRows(MINECRAFT_CONTAINERS),
    readImageUpdateStatus(ctx),
  ])
  return {
    logState: 'pending' as const,
    metricsState: 'pending' as const,
    minecraft: {
      version,
      build,
      reported: null,
      latestVersion,
      healthy: null,
      players: null,
      maxPlayers: null,
      ping: null,
      online: [],
      connect: `${await wanHost()}:${String(MC_PORT)}`,
    },
    builds,
    events: [],
    roster,
    update,
    versionStatus,
    images,
    imageStatus,
  }
}

/**
 * The roster, with what Mojang and the log say about each account.
 *
 * The last join is the controller's, read from the log over 30 days (the
 * events panel's week is too short to answer "has this person ever come").
 * Failure anywhere is
 * a thinner row, never a missing one: the list itself comes from the site
 * document, which is always readable.
 */
async function minecraftRoster(ctx: Ctx): Promise<MinecraftData['roster']> {
  const { roster } = await import('../../../core/site/players')
  const { committed, desired } = await roster(ctx, 'minecraft')

  const was = new Map(committed.map((p) => [p.uuid, p]))
  const will = new Set(desired.map((p) => p.uuid))
  const rows = [
    ...desired.map((p) => ({
      p,
      state: was.has(p.uuid) ? ('applied' as const) : ('adding' as const),
      opPending: was.has(p.uuid) && was.get(p.uuid)?.op !== p.op,
    })),
    ...committed
      .filter((p) => !will.has(p.uuid))
      .map((p) => ({ p, state: 'removing' as const, opPending: false })),
  ]

  // The profiles (name now, skin, cape, head) are the controller's feed
  // reader's (`gaming.minecraft.profiles`): every row is left as a null
  // profile leaves it, which its fill replaces.
  return rows
    .map(({ p, state, opPending }) => ({
      name: p.name,
      uuid: p.uuid,
      op: p.op,
      state,
      opPending,
      renamed: null,
      model: null,
      cape: false,
      head: null,
      // The last join is the controller's to fill, from the log.
      lastSeen: null,
    }))
    .sort((a, b) => a.name.toLowerCase().localeCompare(b.name.toLowerCase()))
}

/**
 * What the tab leaves for Paper's builds since the pin: the controller's feed
 * reader fills them (`gaming.minecraft.feeds`). Shaped as a CommitGap so it
 * renders through the same Changelog panel the branch-tracking images use.
 */
function unreachedBuilds(version: string | null, build: string | null): CommitGap {
  const empty: CommitGap = { running: build, builtOn: null, behind: [], note: null }
  return version === null || build === null
    ? empty
    : { ...empty, note: 'Could not reach the PaperMC build API.' }
}
