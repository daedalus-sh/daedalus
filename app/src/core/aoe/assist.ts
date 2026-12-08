// What the Age of Empires MCP tools answer with (host/mcp/aoe.ts): the game
// being played or the kept games, read through ingest.ts and summed up by
// lib/aoe/brief.ts. Everything here reads.

import { analyse, type GameSummary, type Lobby } from '../../lib/aoe/analysis'
import { brief, resultOf, review } from '../../lib/aoe/brief'
import { held } from './ingest'

/** The views of the picture a reader may ask for. */
export const VIEWS = ['full', 'minimap', 'resources'] as const
export type View = (typeof VIEWS)[number]

/**
 * The minimap in the game's default interface: the bottom-right corner, a
 * square about a fifth of the window's height. A moved or scaled interface
 * misses it; `region` then cuts by hand.
 */
function minimap(w: number, h: number): [number, number, number, number] {
  const side = 0.24 * h
  return [1 - side / w, 1 - side / h, 1, 1]
}

/**
 * The resource bar in the game's default interface: the top-left corner,
 * wood, food, gold and stone stockpiles, then the population and the idle
 * villagers. The recording holds only their sum; this is where the split is.
 * The interface scales with the window's height, so the strip is a height
 * and a width measured in heights.
 */
function resourceBar(w: number, h: number): [number, number, number, number] {
  return [0, 0, Math.min(1, (0.8 * h) / w), 0.06]
}

const CUTS: Record<View, ((w: number, h: number) => [number, number, number, number]) | null> = {
  full: null,
  minimap,
  resources: resourceBar,
}

async function names() {
  return (await import('./catalogue')).names()
}

/** The machine reading a game now, or the one heard from last. */
async function reader() {
  const { readLive } = await import('./read')
  const live = await readLive()
  const m = live.machines.find((x) => x.playing !== null) ?? live.machines[0] ?? null
  return { m, game: live.game }
}

export async function screen(args: {
  view: View
  region: [number, number, number, number] | null
}) {
  const { m } = await reader()
  if (m === null) return null
  const { screenSince } = await import('../league/screen')
  const shot = screenSince(m.id, null, 'aoe')
  if (shot === null) return null
  const { cut } = await import('../league/picture')
  const region = args.region ?? CUTS[args.view]?.(shot.width, shot.height) ?? null
  return {
    picture: cut(shot, region),
    ageSecs: Math.round((Date.now() - Date.parse(shot.at)) / 1000),
    window: `${String(shot.width)}x${String(shot.height)}`,
    view: args.region === null ? args.view : 'region',
  }
}

/** Everything known about the game being played, or where things stand. */
export async function now(args: {
  since: number | null
  window: number | null
  picture: View | null
}) {
  const { m, game } = await reader()
  const picture = args.picture === null ? null : await screen({ view: args.picture, region: null })
  if (m === null) {
    return {
      data: {
        state:
          'No machine has reported Age of Empires. The agent (0.35 or later) on the Mac or Windows PC finds the game by itself.',
      },
      picture,
    }
  }
  if (game === null || !game.live) {
    const h = await history({ limit: 3 })
    return {
      data: {
        state: 'not in a game',
        reader: {
          machine: m.name,
          recordingsFound: m.found,
          recordings: m.recordings,
          ...(m.error === null ? {} : { error: m.error }),
        },
        lastGames: h.games,
        form: h.form,
      },
      picture,
    }
  }
  const g = await held(game.key)
  const n = await names()
  const data = brief({
    lobby: g?.lobby ?? (game.lobby as Lobby),
    analysis: game.analysis,
    ops: g?.ops ?? [],
    names: n,
    live: true,
    holding: game.status?.holding === true,
    since: args.since,
    window: args.window ?? 60,
  })
  return { data: { ...data, machine: m.name }, picture }
}

export async function history(args: { limit: number }) {
  const { readGames } = await import('./read')
  const { games } = await readGames()
  const rows = games.map((g) => {
    const s = g.summary as Partial<GameSummary>
    const players = s.players ?? []
    const me = players.find((p) => p.me)
    return {
      key: g.key,
      started: g.startedAt,
      map: s.map ?? null,
      length: s.duration === undefined ? null : Math.round(s.duration / 60_000),
      result: resultOf(players.map((p) => ({ me: p.me, resigned: p.resigned }))),
      civ: me?.civ ?? null,
      against: players.filter((p) => !p.me).map((p) => `${p.name} (${p.civ})`),
      ages: me?.ages ?? {},
    }
  })
  const finished = rows.filter((r) => r.result !== null).slice(0, 20)
  const wins = finished.filter((r) => r.result === 'win').length
  const mean = (age: string) => {
    const xs = rows
      .slice(0, 20)
      .map((r) => (r.ages as Record<string, number>)[age])
      .filter((v): v is number => typeof v === 'number' && v > 0)
    if (xs.length === 0) return null
    const ms = xs.reduce((s, v) => s + v, 0) / xs.length
    const sec = Math.round(ms / 1000)
    return `${String(Math.floor(sec / 60))}:${String(sec % 60).padStart(2, '0')}`
  }
  const civs = new Map<string, number>()
  for (const r of rows.slice(0, 20)) if (r.civ !== null) civs.set(r.civ, (civs.get(r.civ) ?? 0) + 1)
  return {
    games: rows.slice(0, args.limit).map((r) => ({
      ...r,
      ages: Object.fromEntries(
        Object.entries(r.ages).map(([k, v]) => {
          const sec = Math.round(Number(v) / 1000)
          return [k, `${String(Math.floor(sec / 60))}:${String(sec % 60).padStart(2, '0')}`]
        }),
      ),
    })),
    form: {
      record: `${String(wins)}W ${String(finished.length - wins)}L`,
      over: finished.length,
      meanAges: { feudal: mean('feudal'), castle: mean('castle'), imperial: mean('imperial') },
      civs: Object.fromEntries([...civs].sort((a, b) => b[1] - a[1])),
    },
  }
}

export async function match(args: { key: string }) {
  const g = await held(args.key)
  if (g === undefined || g.lobby === null) throw new Error(`no game ${args.key} is kept`)
  const n = await names()
  return review(g.lobby, analyse(g.lobby, g.ops, n), n)
}
