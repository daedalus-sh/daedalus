// The League frames the controller hands over (`nodes.league`, one per key
// that moved on a machine; agent/src/node/league/), into memory for the live
// page and into the three tables for everything after (host/schema.ts).
//
// **Which game a frame belongs to.** The client names the game it is in:
// champion select's session and the gameflow session carry its gameId, and
// the end-of-game block its own. The newest id named is the machine's
// current game, and every frame pushed while the client is in a game's
// phases (champion select through end of game) is kept as that game's —
// the live game's every second among them. The live API names no game, so
// a live frame with no current game is shown and not kept.
//
// **Bounded.** Frames are stored as diffs (lib/league/diff.ts) with a full
// body every `FULL_EVERY` of the same key; the live game's row in
// league_latest and its `live` column are written at most every
// `LIVE_WRITE_MS` (the page reads memory, not the table); frames are kept
// for the newest `FRAME_GAMES` games and game rows for the newest
// `GAMES_KEPT` (`prune`, after every game).
//
// One frame at a time, in arrival order (`chain`): a frame's diff is against
// the one before it. A backlog past `MAX_BACKLOG` drops frames rather than
// grow — the machine pushes every key again within minutes.

import type { LeagueFrame } from '../../host/controller/generated'
import { machinesAtController } from '../../host/machines-door'
import { diff, isEmpty } from '../../lib/league/diff'
import {
  type GameSummary,
  gameIdOf,
  gameSummary,
  LIVE_KEY,
  PHASE_KEYS,
} from '../../lib/league/summary'

export const FRAME_GAMES = 3
export const GAMES_KEPT = 200
const FULL_EVERY = 60
const LIVE_WRITE_MS = 10_000
const MAX_BACKLOG = 2_000

/** The phases whose frames belong to the current game. */
const GAME_PHASES = new Set([
  'ChampSelect',
  'GameStart',
  'InProgress',
  'Reconnect',
  'WaitingForStats',
  'PreEndOfGame',
  'EndOfGame',
])

const DETAIL = /^\/lol-match-history\/v1\/games\/(\d+)$/
const TIMELINE = /^\/lol-match-history\/v1\/game-timelines\/(\d+)$/

export type Latest = { kind: string; key: string; seq: number; at: string; body: unknown }

type NodeState = {
  latest: Map<string, Latest>
  phase: string | null
  gameId: number | null
  /** The next frame number of the current game; null until read. */
  n: number | null
  /** Per key of the current game: its last body and frames since a full one. */
  prev: Map<string, { body: unknown; since: number }>
  liveWrittenAt: number
  summary: Partial<GameSummary>
}

const SLOT = Symbol.for('daedalus.league')
type Slot = {
  nodes: Map<string, NodeState>
  chain: Promise<void>
  backlog: number
  hydrated: Promise<void> | null
}
const holder = globalThis as unknown as Record<symbol, Slot | undefined>
function slot(): Slot {
  let s = holder[SLOT]
  if (s === undefined) {
    s = { nodes: new Map(), chain: Promise.resolve(), backlog: 0, hydrated: null }
    holder[SLOT] = s
  }
  return s
}

const slotKey = (kind: string, key: string) => `${kind}\u0000${key}`

function state(id: string): NodeState {
  const s = slot()
  let st = s.nodes.get(id)
  if (st === undefined) {
    st = {
      latest: new Map(),
      phase: null,
      gameId: null,
      n: null,
      prev: new Map(),
      liveWrittenAt: 0,
      summary: {},
    }
    s.nodes.set(id, st)
  }
  return st
}

/** Take one frame (host/controller/client.ts calls this per event). Never throws. */
export function ingest(id: string, frame: LeagueFrame): void {
  const s = slot()
  if (s.backlog >= MAX_BACKLOG) return
  s.backlog++
  s.chain = s.chain
    .then(() => handle(id, frame))
    .catch((err: unknown) =>
      console.warn(
        `league: a frame of ${id} (${frame.key || frame.kind}) was not kept: ${String(err)}`,
      ),
    )
    .finally(() => {
      s.backlog--
    })
}

async function repo() {
  return import('../../lib/repo/league')
}

async function handle(id: string, f: LeagueFrame): Promise<void> {
  const r = await repo()
  const st = state(id)
  const k = slotKey(f.kind, f.key)
  const prevLatest = st.latest.get(k)
  st.latest.set(k, { kind: f.kind, key: f.key, seq: f.seq, at: f.at, body: f.body })

  const live = f.kind === 'live'
  if (live) (await import('./track')).observe(id, f.body)
  // Once the controller owns the machines (wave 6.3.4) it keeps the game
  // tables (agent/src/service/web/games.rs): memory only here.
  if (machinesAtController()) return
  const now = Date.now()
  if (!live || f.body === null || now - st.liveWrittenAt >= LIVE_WRITE_MS) {
    await r.putLatest({
      nodeId: id,
      kind: f.kind,
      key: f.key,
      seq: f.seq,
      at: new Date(f.at),
      body: f.body,
    })
  }

  if (f.kind === 'client') {
    const b = f.body as { phase?: unknown } | null
    st.phase = typeof b?.phase === 'string' ? b.phase : null
    return
  }

  // A game's full record or timeline from the match history: its own row.
  const detail = f.kind === 'lcu' ? DETAIL.exec(f.key) : null
  const timeline = f.kind === 'lcu' ? TIMELINE.exec(f.key) : null
  if ((detail !== null || timeline !== null) && f.body !== null) {
    const gameId = Number((detail ?? timeline)?.[1])
    const row = await r.ensureGame(gameId, { nodeId: id })
    if (detail !== null) {
      const summary = gameSummary(row.summary as Partial<GameSummary>, {
        detail: f.body,
        puuid: puuidOf(st),
      })
      const created = (f.body as { gameCreation?: unknown }).gameCreation
      await r.updateGame(gameId, {
        detail: f.body,
        summary,
        ...(row.startedAt === null && typeof created === 'number'
          ? { startedAt: new Date(created) }
          : {}),
      })
    } else {
      await r.updateGame(gameId, { timeline: f.body })
    }
    return
  }

  // A newly named game becomes the current one.
  const named = f.kind === 'lcu' ? gameIdOf(f.key, f.body) : null
  if (named !== null && named !== st.gameId && (f.key !== PHASE_KEYS.eog || st.gameId === null)) {
    await switchGame(id, st, named, f)
  }
  if (named !== null && f.key === PHASE_KEYS.eog && named !== st.gameId) {
    // The end of a game that is not the current one: its row only.
    const row = await r.ensureGame(named, { nodeId: id })
    await r.updateGame(named, {
      eog: f.body,
      summary: gameSummary(row.summary as Partial<GameSummary>, { eog: f.body }),
    })
    return
  }

  const inGame = st.phase !== null && GAME_PHASES.has(st.phase)
  if (st.gameId === null || !(inGame || live)) return
  const gameId = st.gameId

  // The frame, as a diff against the key's last one.
  st.n ??= await r.nextFrame(gameId)
  const before = st.prev.get(k)
  const full = before === undefined || before.since + 1 >= FULL_EVERY
  const d = full ? null : diff(before.body, f.body)
  if (d !== null && isEmpty(d) && prevLatest !== undefined) return
  await r.insertFrames([
    {
      gameId,
      n: st.n,
      at: new Date(f.at),
      kind: f.kind,
      key: f.key,
      gameTime: live ? gameTimeOf(f.body) : null,
      full,
      body: full ? f.body : d,
    },
  ])
  st.n++
  st.prev.set(k, { body: f.body, since: full ? 0 : (before?.since ?? 0) + 1 })

  // The game's own columns, and what the list shows.
  const cols: Parameters<typeof r.updateGame>[1] = { frames: st.n }
  if (f.key === PHASE_KEYS.champSelect && f.body !== null) cols.champSelect = f.body
  if (f.key === PHASE_KEYS.gameflow && f.body !== null) {
    cols.session = f.body
    st.summary = gameSummary(st.summary, { session: f.body })
    cols.summary = st.summary
  }
  if (f.key === PHASE_KEYS.eog && f.body !== null) {
    cols.eog = f.body
    cols.endedAt = new Date(f.at)
    st.summary = gameSummary(st.summary, { eog: f.body })
    cols.summary = st.summary
  }
  if (live) {
    if (f.body !== null) {
      if (now - st.liveWrittenAt >= LIVE_WRITE_MS) {
        st.liveWrittenAt = now
        cols.live = f.body
        st.summary = gameSummary(st.summary, { live: f.body })
        cols.summary = st.summary
        if (before === undefined) {
          const t = gameTimeOf(f.body)
          if (t !== null) cols.startedAt = new Date(Date.parse(f.at) - t * 1000)
        }
      }
    } else if (before !== undefined && before.body !== null) {
      // The game ended: what it said last is its final state.
      cols.live = before.body
      cols.endedAt = new Date(f.at)
      st.summary = gameSummary(st.summary, { live: before.body })
      cols.summary = st.summary
    }
  }
  await r.updateGame(gameId, cols)
}

async function switchGame(
  id: string,
  st: NodeState,
  gameId: number,
  f: LeagueFrame,
): Promise<void> {
  const r = await repo()
  const previous = st.gameId
  const row = await r.ensureGame(gameId, { nodeId: id, startedAt: new Date(f.at) })
  st.gameId = gameId
  st.n = null
  st.prev.clear()
  st.liveWrittenAt = 0
  st.summary = (row.summary as Partial<GameSummary>) ?? {}
  if (previous !== null) {
    const gone = await r.prune(FRAME_GAMES, GAMES_KEPT)
    if (gone.frames > 0 || gone.games > 0) {
      console.info(
        `league: kept the newest ${FRAME_GAMES} games' frames; ${gone.frames} frames and ${gone.games} games went`,
      )
    }
  }
}

function gameTimeOf(body: unknown): number | null {
  const t = (body as { gameData?: { gameTime?: unknown } } | null)?.gameData?.gameTime
  return typeof t === 'number' ? t : null
}

function puuidOf(st: NodeState): string | null {
  const b = st.latest.get(slotKey('lcu', PHASE_KEYS.summoner))?.body as
    | { puuid?: unknown }
    | undefined
  return typeof b?.puuid === 'string' ? b.puuid : null
}

/**
 * Every machine's newest frames, from memory — filled from league_latest the
 * first time after a start, so the page has the last picture before any
 * machine has pushed again.
 */
export async function latest(): Promise<Map<string, Map<string, Latest>>> {
  const s = slot()
  // One load, shared: a second caller waits for it rather than reading an empty map.
  s.hydrated ??= (async () => {
    const rows = await (await repo()).readLatest()
    for (const row of rows) {
      const st = state(row.nodeId)
      const k = slotKey(row.kind, row.key)
      if (!st.latest.has(k)) {
        st.latest.set(k, {
          kind: row.kind,
          key: row.key,
          seq: row.seq,
          at: row.at.toISOString(),
          body: row.body,
        })
      }
    }
  })()
  try {
    await s.hydrated
  } catch (e) {
    s.hydrated = null // try again on the next read
    throw e
  }
  return new Map([...s.nodes].map(([id, st]) => [id, st.latest]))
}

export { LIVE_KEY }
