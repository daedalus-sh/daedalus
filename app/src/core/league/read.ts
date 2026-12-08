// What the League tab reads: the machines' newest frames from memory
// (ingest.ts), the kept games from the tables, and one game rebuilt frame by
// frame into series. Every body is Riot's and passes through untyped to the
// page's raw view; the typed parts are lib/league/summary.ts's.

import { type Scoreboard, scoreboard } from '../../lib/league/board'
import { apply, type Diff } from '../../lib/league/diff'
import {
  type GameSummary,
  type Json,
  LIVE_KEY,
  type LiveSummary,
  liveSummary,
  PHASE_KEYS,
} from '../../lib/league/summary'
import { FRAME_GAMES, GAMES_KEPT, latest } from './ingest'
import { screenMeta } from './screen'

export type LeagueKey = {
  kind: string
  key: string
  at: string
  seq: number
  bytes: number
  absent: boolean
}

export type LeagueMachine = {
  id: string
  name: string
  client: {
    running: boolean
    phase: string | null
    tls: string | null
    install: string | null
    errors: Record<string, string>
    dropped: number
    at: string
  } | null
  /** The bodies the page draws, by name (lib/league/summary.ts PHASE_KEYS). */
  bodies: Partial<Record<keyof typeof PHASE_KEYS, Json>>
  live: LiveSummary | null
  liveAt: string | null
  /** The newest picture of the game window (screen.ts), without its bytes. */
  screen: { at: string; width: number; height: number } | null
  /** Champion id → name, from the client's champion list (champion select names ids only). */
  champions: Record<number, string>
  keys: LeagueKey[]
}

export type LeagueLive = {
  machines: LeagueMachine[]
  policy: { frameGames: number; gamesKept: number }
}

async function names(): Promise<Map<string, string>> {
  const { allNodeRows } = await import('../../lib/repo/nodes')
  const rows = await allNodeRows()
  return new Map(rows.map((r) => [r.id, r.policy?.displayName?.trim() || r.hostname]))
}

/** Every machine that has pushed League frames, the one playing first. */
export async function readLive(): Promise<LeagueLive> {
  const worth = await (await import('./catalogue')).worthOf()
  const [all, named] = await Promise.all([latest(), names()])
  const machines: LeagueMachine[] = []
  for (const [id, frames] of all) {
    const get = (kind: string, key: string) => frames.get(`${kind}\u0000${key}`)
    const c = get('client', '')
    const cb = (c?.body ?? null) as Record<string, unknown> | null
    const bodies: LeagueMachine['bodies'] = {}
    for (const [name, key] of Object.entries(PHASE_KEYS) as [keyof typeof PHASE_KEYS, string][]) {
      // The history is the games list's, read from the tables; not sent every second.
      if (name === 'history') continue
      const f = get('lcu', key)
      if (f !== undefined && f.body !== null) bodies[name] = f.body as Json
    }
    const lf = get('live', LIVE_KEY)
    machines.push({
      id,
      name: named.get(id) ?? id,
      client:
        cb === null
          ? null
          : {
              running: cb.running === true,
              phase: typeof cb.phase === 'string' ? cb.phase : null,
              tls: typeof cb.tls === 'string' ? cb.tls : null,
              install: typeof cb.install === 'string' ? cb.install : null,
              errors: (typeof cb.errors === 'object' && cb.errors !== null
                ? cb.errors
                : {}) as Record<string, string>,
              dropped: typeof cb.dropped === 'number' ? cb.dropped : 0,
              at: c?.at ?? '',
            },
      bodies,
      live: lf?.body == null ? null : liveSummary(lf.body, worth),
      liveAt: lf?.body == null ? null : lf.at,
      screen: screenMeta(id, 'game'),
      champions: championNames(get('lcu', CHAMPIONS)?.body),
      keys: [...frames.values()]
        .map((f) => ({
          kind: f.kind,
          key: f.key,
          at: f.at,
          seq: f.seq,
          bytes: f.body === null ? 0 : JSON.stringify(f.body).length,
          absent: f.body === null,
        }))
        .sort((a, b) => a.kind.localeCompare(b.kind) || a.key.localeCompare(b.key)),
    })
  }
  machines.sort(
    (a, b) =>
      Number(b.client?.running ?? false) - Number(a.client?.running ?? false) ||
      (b.client?.at ?? '').localeCompare(a.client?.at ?? ''),
  )
  return { machines, policy: { frameGames: FRAME_GAMES, gamesKept: GAMES_KEPT } }
}

/** One key's newest body on one machine, whole. */
export async function readKey(
  node: string,
  kind: string,
  key: string,
): Promise<{ at: string; body: Json } | null> {
  const f = (await latest()).get(node)?.get(`${kind}\u0000${key}`)
  return f === undefined ? null : { at: f.at, body: f.body as Json }
}

export type GameListItem = {
  gameId: number
  startedAt: string | null
  endedAt: string | null
  summary: GameSummary
  frames: number
  has: { detail: boolean; timeline: boolean; eog: boolean }
}

export async function readGames(limit = 50): Promise<{
  games: GameListItem[]
  storage: { table: string; bytes: number; rows: number }[]
}> {
  const r = await import('../../lib/repo/league')
  const [rows, storage, nodes] = await Promise.all([r.listGames(limit), r.sizes(), latest()])
  // A game from the match history names its champion by id alone.
  const names: Record<number, string> = {}
  for (const keys of nodes.values()) {
    Object.assign(names, championNames(keys.get(`lcu\u0000${CHAMPIONS}`)?.body))
  }
  // The lowest id for a name: special modes add copies (Warwick 60019).
  const ids = new Map<string, number>()
  for (const [k, v] of Object.entries(names)) if (!ids.has(v)) ids.set(v, Number(k))
  return {
    games: rows.map((g) => {
      const summary = g.summary as GameSummary
      const id = summary.championId
      return {
        gameId: g.gameId,
        startedAt: g.startedAt?.toISOString() ?? null,
        endedAt: g.endedAt?.toISOString() ?? null,
        summary: {
          ...summary,
          champion: summary.champion ?? (id == null ? null : (names[id] ?? null)),
          championId: id ?? (summary.champion == null ? null : (ids.get(summary.champion) ?? null)),
        },
        frames: g.frames,
        has: { detail: g.hasDetail, timeline: g.hasTimeline, eog: g.hasEog },
      }
    }),
    storage,
  }
}

/** One point of a game's live series. */
export type GamePoint = {
  t: number
  teams: Record<string, { kills: number; itemGold: number }>
  me: { gold: number | null; level: number | null; cs: number | null }
  players: {
    champion: string
    team: string
    level: number | null
    cs: number
    kills: number
    deaths: number
    assists: number
    itemGold: number
  }[]
}

export type GameDetail = {
  gameId: number
  summary: GameSummary
  startedAt: string | null
  endedAt: string | null
  series: GamePoint[]
  final: LiveSummary | null
  /** The final scoreboard, from the match history's record (lib/league/board.ts). */
  board: Scoreboard | null
  keys: { kind: string; key: string; count: number; bytes: number }[]
  bodies: {
    champSelect: Json
    session: Json
    eog: Json
    detail: Json
    timeline: Json
    live: Json
  }
}

/** The most points a series carries to the page. */
const MAX_POINTS = 360

export async function readGame(gameId: number): Promise<GameDetail | null> {
  const worth = await (await import('./catalogue')).worthOf()
  const r = await import('../../lib/repo/league')
  const g = await r.getGame(gameId)
  if (g === undefined) return null
  const [frames, keys] = await Promise.all([
    r.framesOf(gameId, 'live', LIVE_KEY),
    r.frameKeys(gameId),
  ])
  const points: GamePoint[] = []
  let body: unknown = null
  for (const f of frames) {
    body = f.full ? f.body : apply(body, f.body as Diff)
    const s = body === null ? null : liveSummary(body, worth)
    if (s === null) continue
    const players = Object.values(s.teams).flatMap((t) => t.players)
    const me = players.find((p) => p.riotId === s.me.riotId)
    points.push({
      t: s.gameTime,
      teams: Object.fromEntries(
        Object.entries(s.teams).map(([k, t]) => [k, { kills: t.kills, itemGold: t.itemGold }]),
      ),
      me: { gold: s.me.gold, level: s.me.level, cs: me?.cs ?? null },
      players: players.map((p) => ({
        champion: p.champion,
        team: p.team,
        level: p.level,
        cs: p.cs,
        kills: p.kills,
        deaths: p.deaths,
        assists: p.assists,
        itemGold: p.itemGold,
      })),
    })
  }
  const step = Math.max(1, Math.ceil(points.length / MAX_POINTS))
  const series = points.filter((_, i) => i % step === 0 || i === points.length - 1)
  return {
    gameId,
    summary: g.summary as GameSummary,
    startedAt: g.startedAt?.toISOString() ?? null,
    endedAt: g.endedAt?.toISOString() ?? null,
    series,
    final: g.live === null ? null : liveSummary(g.live, worth),
    board: scoreboard(g.detail, await puuidOf(g.nodeId)),
    keys,
    bodies: {
      champSelect: g.champSelect as Json,
      session: g.session as Json,
      eog: g.eog as Json,
      detail: g.detail as Json,
      timeline: g.timeline as Json,
      live: g.live as Json,
    },
  }
}

const CHAMPIONS = '/lol-champions/v1/owned-champions-minimal'

function championNames(body: unknown): Record<number, string> {
  const out: Record<number, string> = {}
  if (!Array.isArray(body)) return out
  for (const c of body as { id?: unknown; name?: unknown }[]) {
    if (typeof c.id === 'number' && typeof c.name === 'string') out[c.id] = c.name
  }
  return out
}

/** Who plays on `node`, by the client's own summoner. */
async function puuidOf(node: string | null): Promise<string | null> {
  const b = (node === null ? undefined : (await latest()).get(node))?.get(
    `lcu\u0000${PHASE_KEYS.summoner}`,
  )?.body as { puuid?: unknown } | null | undefined
  return typeof b?.puuid === 'string' ? b.puuid : null
}
