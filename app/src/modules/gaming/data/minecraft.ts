import { controllerInput } from '../../../core/bridge'
import type { Ctx } from '../../../core/ctx'
import type { ImageUpdateStatus } from '../../../host/image-update'
import type { VersionUpdateStatus } from '../../../host/version-update'
import type { Commit, CommitGap } from '../../../lib/dashboard/github'
import type { UpdateRow } from '../../../lib/dashboard/update-rows'
import { getJson } from '../../../lib/http'
import { loadMinecraftUpdate, type MinecraftUpdate } from './minecraft-update'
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

const PAPER_API = 'https://fill.papermc.io/v3/projects/paper'
const PAPER_REPO = 'https://github.com/PaperMC/Paper/commit'
const MC_PORT = 25565

export async function loadMinecraft(ctx: Ctx): Promise<MinecraftData> {
  const version = ctx.env('MINECRAFT_VERSION') ?? null
  const build = ctx.env('MINECRAFT_PAPER_BUILD') ?? null
  // The controller reads Mojang's and Paper's feeds (`gaming.minecraft.feeds`):
  // leave them as a failed read gives them.
  const own = controllerInput('gaming.minecraft.feeds')

  const { readVersionUpdateStatus } = await import('../../../host/version-update')
  const { readImageUpdateStatus } = await import('../../../host/image-update')
  const { updateRows } = await import('../../../lib/dashboard/update-rows')
  // mc-monitor's figures (health, players, ping, the reported version, the
  // day's player count) and the log's joins and leaves are the controller's to
  // fill (`gaming.minecraft.metrics`, `gaming.activity.loki`).
  const [latestVersion, builds, roster, versionStatus, images, imageStatus] = await Promise.all([
    own ? null : latestRelease(),
    own ? unreachedBuilds(version, build) : paperBuilds(version, build),
    minecraftRoster(ctx),
    readVersionUpdateStatus(ctx),
    updateRows(MINECRAFT_CONTAINERS),
    readImageUpdateStatus(ctx),
  ])
  // After the rest: it needs Mojang's newest release, which the batch above read.
  // With no pin it reads nothing and answers no update.
  const update = await loadMinecraftUpdate(
    ctx,
    own ? { version: null, build: null } : { version, build },
    latestVersion,
  )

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
  const { profileOf, roster } = await import('../../../core/site/players')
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

  // The profiles are the controller's feed reader's at `rust`
  // (`gaming.minecraft.profiles`): every row as a null profile leaves it.
  const profiles = controllerInput('gaming.minecraft.profiles')
    ? rows.map(() => null)
    : await Promise.all(rows.map((r) => profileOf(r.p.uuid)))
  return rows
    .map(({ p, state, opPending }, i) => {
      const prof = profiles[i] ?? null
      const now = prof?.name ?? null
      return {
        name: p.name,
        uuid: p.uuid,
        op: p.op,
        state,
        opPending,
        renamed: now !== null && now !== p.name ? now : null,
        model: prof?.model ?? null,
        cape: prof?.cape ?? false,
        head: prof?.head ?? null,
        // The last join is the controller's to fill, from the log.
        lastSeen: null,
      }
    })
    .sort((a, b) => a.name.toLowerCase().localeCompare(b.name.toLowerCase()))
}

/** Mojang's own idea of current. One field, from the launcher's manifest. */
async function latestRelease(): Promise<string | null> {
  const body = await getJson<{ latest?: { release?: string } }>(
    'https://launchermeta.mojang.com/mc/game/version_manifest_v2.json',
  )
  return body?.latest?.release ?? null
}

/**
 * Paper builds published after the one pinned, flattened to their commits.
 *
 * Shaped as a CommitGap so it renders through the same Changelog panel the
 * branch-tracking images use, which is the honest comparison: Paper cuts a
 * build per handful of commits, so "three builds behind" means nothing on its
 * own and the commit subjects mean everything.
 *
 * Ordered oldest-first to match what that panel expects.
 */
/** What `paperBuilds` answers when Paper's build API does not. */
function unreachedBuilds(version: string | null, build: string | null): CommitGap {
  const empty: CommitGap = { running: build, builtOn: null, behind: [], note: null }
  return version === null || build === null
    ? empty
    : { ...empty, note: 'Could not reach the PaperMC build API.' }
}

async function paperBuilds(version: string | null, build: string | null): Promise<CommitGap> {
  const empty: CommitGap = { running: build, builtOn: null, behind: [], note: null }
  if (version === null || build === null) return empty

  const list = await getJson<
    {
      id: number
      time: string
      channel: string
      commits?: { sha: string; time: string; message: string }[]
    }[]
  >(`${PAPER_API}/versions/${encodeURIComponent(version)}/builds`)

  if (list === null) {
    return { ...empty, note: 'Could not reach the PaperMC build API.' }
  }

  const pinned = Number(build)
  const running = list.find((b) => b.id === pinned)

  const behind: Commit[] = list
    // STABLE only: experimental builds are not what this server is pinned to
    // follow, and listing them would count a gap that does not exist.
    .filter((b) => b.id > pinned && b.channel === 'STABLE')
    .sort((a, b) => a.id - b.id)
    .flatMap((b) =>
      (b.commits ?? []).map((c) => ({
        sha: c.sha.slice(0, 7),
        date: c.time.slice(0, 10),
        // Paper commit messages are a subject line and then a body explaining
        // it; the subject is the part that fits on a row.
        subject: c.message.split('\n')[0] ?? '',
        url: `${PAPER_REPO}/${c.sha}`,
      })),
    )

  return {
    running: build,
    builtOn: running?.time.slice(0, 10) ?? null,
    behind,
    note:
      running === undefined
        ? 'The pinned build is not in Paper’s list for this version — it may have aged out.'
        : null,
  }
}
