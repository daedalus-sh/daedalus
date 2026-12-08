import type { Ctx } from '../../../core/ctx'
import type { GameListItem, LeagueLive } from '../../../core/league/read'

// League of Legends: what the machines' agents read from the client and the
// game (agent/src/node/league/), as core/league/ keeps it. The page polls the
// live half every second itself (server/league.ts); this is its first paint.

export type LeagueData = {
  live: LeagueLive
  games: GameListItem[]
  storage: { table: string; bytes: number; rows: number }[]
}

export async function loadLeague(_ctx: Ctx): Promise<LeagueData> {
  const { readLive, readGames } = await import('../../../core/league/read')
  const [live, g] = await Promise.all([readLive(), readGames()])
  return { live, games: g.games, storage: g.storage }
}
