import type { AoeListItem, AoeLive } from '../../../core/aoe/read'
import type { Ctx } from '../../../core/ctx'

// Age of Empires II: what the machines' agents read from the game's
// recordings (agent/src/node/aoe/), as core/aoe/ keeps it. The page polls
// the live half itself (server/aoe.ts); this is its first paint.

export type AoeData = {
  live: AoeLive
  games: AoeListItem[]
  storage: { table: string; bytes: number; rows: number }[]
}

export async function loadAoe(_ctx: Ctx): Promise<AoeData> {
  const { readLive, readGames } = await import('../../../core/aoe/read')
  const [live, g] = await Promise.all([readLive(), readGames()])
  return { live, games: g.games, storage: g.storage }
}
