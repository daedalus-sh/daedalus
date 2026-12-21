import { fromImage, gameImages, gameRows, gameSize, newestFirst } from '../../host/machines-rows'
import { leagueFrames, leagueGames, leagueLatest } from '../../host/machines-shapes'

// The League tables' rows: the controller's (agent/src/service/web/games.rs),
// read from its store (host/machines-rows.ts), answering as their SQL did.
// Since wave 6.3.6 the app has no tables of its own for them, and writes none
// (core/league/ingest.ts keeps memory only).

/** A game's large columns, left out of the list. */
const LARGE = ['champ_select', 'session', 'live', 'eog', 'detail', 'timeline']

export type LatestRow = typeof leagueLatest.$inferSelect
export type GameRow = typeof leagueGames.$inferSelect
export type FrameRow = typeof leagueFrames.$inferSelect

export async function readLatest(): Promise<LatestRow[]> {
  return gameRows('league_latest', leagueLatest)
}

export async function getGame(gameId: number): Promise<GameRow | undefined> {
  const [row] = await gameRows('league_games', leagueGames, {
    only: { column: 'game_id', value: gameId },
  })
  return row
}

/** The newest games, without their large columns. */
export async function listGames(limit: number) {
  const images = await gameImages('league_games', { omit: LARGE })
  const rows = images.map((image) => ({ image, ...fromImage(leagueGames, image) }))
  return newestFirst(rows)
    .slice(0, limit)
    .map((g) => ({
      gameId: g.gameId,
      nodeId: g.nodeId,
      startedAt: g.startedAt,
      endedAt: g.endedAt,
      summary: g.summary,
      frames: g.frames,
      hasDetail: g.image.detail === true,
      hasTimeline: g.image.timeline === true,
      hasEog: g.image.eog === true,
    }))
}

export async function framesOf(gameId: number, kind?: string, key?: string): Promise<FrameRow[]> {
  const rows = await gameRows('league_frames', leagueFrames, {
    only: { column: 'game_id', value: gameId },
  })
  return rows
    .filter((f) => (kind === undefined || f.kind === kind) && (key === undefined || f.key === key))
    .sort((a, b) => a.n - b.n)
}

/**
 * How many frames each key of a game has, by kind and key, as the
 * controller's `league.match` lists them. A frame's `body_bytes` is the
 * `pg_column_size(body)` Postgres reported, or the one the controller
 * reckoned the same way (agent/src/service/web/games/stored.rs).
 */
export async function frameKeys(gameId: number) {
  const images = await gameImages('league_frames', {
    only: { column: 'game_id', value: gameId },
    omit: ['body'],
  })
  const groups = new Map<
    string,
    { kind: string; key: string; count: number; bytes: number | null }
  >()
  for (const f of images) {
    const kind = String(f.kind)
    const key = String(f.key)
    const id = `${kind}\u0000${key}`
    const g = groups.get(id) ?? { kind, key, count: 0, bytes: null }
    g.count++
    if (typeof f.body_bytes === 'number') g.bytes = (g.bytes ?? 0) + f.body_bytes
    groups.set(id, g)
  }
  const order = (a: string, b: string) => (a < b ? -1 : a > b ? 1 : 0)
  // `bytes` is null when no frame of the key has a body, as SQL's `sum` is.
  return [...groups.values()]
    .sort((a, b) => order(a.kind, b.kind) || order(a.key, b.key))
    .map((g) => g as { kind: string; key: string; count: number; bytes: number })
}

/** What the tables hold, for the page's footer: the controller's rows and bytes. */
export async function sizes() {
  const tables = ['league_latest', 'league_games', 'league_frames'] as const
  return Promise.all(
    tables.map(async (table) => {
      const { rows, bytes } = await gameSize(table)
      return { table, bytes, rows }
    }),
  )
}
