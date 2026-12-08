// What the Age of Empires tab reads: each machine's reader, the game being
// played (from memory, ingest.ts), the kept games and one game analysed
// (lib/aoe/analysis.ts).

import {
  type Analysis,
  analyse,
  type GameSummary,
  type Lobby,
  type Names,
  summarise,
} from '../../lib/aoe/analysis'
import { screenMeta } from '../league/screen'
import { clients, GAMES_KEPT, held, type Status } from './ingest'

/** A game heard from this recently is being read now. */
const HEARD_MS = 30_000

export type AoeMachine = {
  id: string
  name: string
  at: string
  found: boolean
  dirs: string[]
  looked: string[]
  recordings: number
  playing: { key: string; file: string | null } | null
  error: string | null
  dropped: number
  screen: { at: string; width: number; height: number } | null
}

export type AoeGame = {
  key: string
  nodeId: string | null
  /** The lobby without the map's tiles (`map` below carries those). */
  lobby: Omit<Lobby, 'map'>
  map: Lobby['map'] & { palette: Record<number, string> }
  status: Status | null
  /** Whether frames of it are arriving now. */
  live: boolean
  analysis: Analysis
  summary: GameSummary
}

export type AoeLive = { machines: AoeMachine[]; game: AoeGame | null; gamesKept: number }

export type AoeListItem = {
  key: string
  nodeId: string | null
  startedAt: string | null
  endedAt: string | null
  ops: number
  live: boolean
  summary: Partial<GameSummary>
}

async function nodeNames(): Promise<Map<string, string>> {
  const { allNodeRows } = await import('../../lib/repo/nodes')
  const rows = await allNodeRows()
  return new Map(rows.map((r) => [r.id, r.policy?.displayName?.trim() || r.hostname]))
}

const strings = (v: unknown): string[] =>
  Array.isArray(v) ? v.filter((x): x is string => typeof x === 'string') : []

export async function readGame(key: string): Promise<AoeGame | null> {
  const g = await held(key)
  if (g === undefined || g.lobby === null) return null
  const names = await (await import('./catalogue')).names()
  const analysis = analyse(g.lobby, g.ops, names)
  const { map, ...lobby } = g.lobby
  const palette: Record<number, string> = {}
  for (const id of new Set(Buffer.from(map.terrain ?? '', 'base64'))) {
    const colour = names.terrain(id)
    if (colour !== undefined) palette[id] = colour
  }
  return {
    key,
    nodeId: g.nodeId,
    lobby,
    map: { ...map, palette },
    status: g.status,
    live: g.status?.live === true && Date.now() - g.heardAt < HEARD_MS,
    analysis,
    summary: summarise(g.lobby, analysis, names),
  }
}

export async function readLive(): Promise<AoeLive> {
  const [all, names] = await Promise.all([clients(), nodeNames()])
  const machines: AoeMachine[] = [...all].map(([id, c]) => {
    const b = c.body ?? {}
    const p = b.playing as { key?: unknown; file?: unknown } | null | undefined
    const shot = screenMeta(id, 'aoe')
    return {
      id,
      name: names.get(id) ?? id,
      at: c.at,
      found: b.found === true,
      dirs: strings(b.dirs),
      looked: strings(b.looked),
      recordings: typeof b.recordings === 'number' ? b.recordings : 0,
      playing:
        typeof p?.key === 'string'
          ? { key: p.key, file: typeof p.file === 'string' ? p.file : null }
          : null,
      error: typeof b.error === 'string' ? b.error : null,
      dropped: typeof b.dropped === 'number' ? b.dropped : 0,
      screen: shot === null ? null : { at: shot.at, width: shot.width, height: shot.height },
    }
  })
  machines.sort((a, b) => a.name.localeCompare(b.name))
  const playing = machines.find((m) => m.playing !== null)?.playing?.key
  const game = playing === undefined ? null : await readGame(playing)
  return { machines, game, gamesKept: GAMES_KEPT }
}

export async function readGames(): Promise<{
  games: AoeListItem[]
  storage: { table: string; bytes: number; rows: number }[]
}> {
  const r = await import('../../lib/repo/aoe')
  const [rows, storage, names] = await Promise.all([
    r.listGames(GAMES_KEPT),
    r.sizes(),
    (await import('./catalogue')).names(),
  ])
  return {
    games: rows.map((row) => ({
      key: row.key,
      nodeId: row.nodeId,
      startedAt: row.startedAt?.toISOString() ?? null,
      endedAt: row.endedAt?.toISOString() ?? null,
      ops: row.ops,
      live: (row.status as Status | null)?.live === true,
      summary: renamed(row.summary as Partial<GameSummary>, names),
    })),
    storage,
  }
}

/**
 * A kept summary with today's names: the map and civilizations were named
 * when it was written, and a name taught since (catalogue.ts) applies to it.
 */
function renamed(s: Partial<GameSummary>, names: Names): Partial<GameSummary> {
  return {
    ...s,
    ...(s.mapId === undefined ? {} : { map: names.map(s.mapId) ?? s.map }),
    ...(s.players === undefined
      ? {}
      : {
          players: s.players.map((p) => ({
            ...p,
            civ: (p.civId === undefined ? undefined : names.civ(p.civId)) ?? p.civ,
          })),
        }),
  }
}
