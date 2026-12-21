import { gameRows, gameSize, newestFirst } from '../../host/machines-rows'
import { aoeClients, aoeGames, aoeNames, aoeOps } from '../../host/machines-shapes'

// The Age of Empires tables' rows: the controller's
// (agent/src/service/web/games.rs), read from its store
// (host/machines-rows.ts), answering as their SQL did. Since wave 6.3.6 the
// app has no tables of its own for them, and writes none (core/aoe/ingest.ts
// keeps memory only; a taught name is the controller's `aoe.name`).

export type ClientRow = typeof aoeClients.$inferSelect
export type GameRow = typeof aoeGames.$inferSelect

export async function readClients(): Promise<ClientRow[]> {
  return gameRows('aoe_clients', aoeClients)
}

export async function getGame(key: string): Promise<GameRow | undefined> {
  const [row] = await gameRows('aoe_games', aoeGames, { only: { column: 'key', value: key } })
  return row
}

/** The newest games, without their lobbies (a lobby carries the whole map). */
export async function listGames(limit: number) {
  const rows = await gameRows('aoe_games', aoeGames, { omit: ['lobby'] })
  return newestFirst(rows)
    .slice(0, limit)
    .map((g) => ({
      key: g.key,
      nodeId: g.nodeId,
      startedAt: g.startedAt,
      endedAt: g.endedAt,
      updatedAt: g.updatedAt,
      status: g.status,
      summary: g.summary,
      ops: g.ops,
    }))
}

/** Every operation of a game, in order. */
export async function opsOf(key: string): Promise<unknown[]> {
  const rows = await gameRows('aoe_ops', aoeOps, { only: { column: 'key', value: key } })
  return rows.sort((a, b) => a.first - b.first).flatMap((r) => r.ops)
}

/** What the tables hold, for the page's footer: the controller's rows and bytes. */
export async function sizes() {
  const tables = ['aoe_clients', 'aoe_games', 'aoe_ops'] as const
  return Promise.all(
    tables.map(async (table) => {
      const { rows, bytes } = await gameSize(table)
      return { table, bytes, rows }
    }),
  )
}

export type NameRow = typeof aoeNames.$inferSelect

/** Every name the player taught. */
export async function taughtNames(): Promise<NameRow[]> {
  return gameRows('aoe_names', aoeNames)
}
