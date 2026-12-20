import { and, asc, desc, eq, notInArray, sql } from 'drizzle-orm'
import { db, type Executor } from '../../host/db'
import { machinesAtController } from '../../host/machines-door'
import { gameRows, gameSize, newestFirst } from '../../host/machines-rows'
import { aoeClients, aoeGames, aoeNames, aoeOps } from '../../host/schema'

// The Age of Empires tables' rows (host/schema.ts says what each keeps;
// core/aoe/ decides what goes in and when). Once the controller owns the
// machines (`machinesAtController`) it keeps them, and the reads below ask
// it (host/machines-rows.ts), answering as their SQL did; nothing here
// writes them then (core/aoe/ingest.ts keeps memory only, and the names
// the player teaches go to the controller's `aoe.name`).

export type ClientRow = typeof aoeClients.$inferSelect
export type GameRow = typeof aoeGames.$inferSelect
export type GameColumns = Partial<
  Pick<GameRow, 'nodeId' | 'startedAt' | 'endedAt' | 'lobby' | 'status' | 'summary' | 'ops'>
>

export async function putClient(row: ClientRow): Promise<void> {
  await db
    .insert(aoeClients)
    .values(row)
    .onConflictDoUpdate({ target: aoeClients.nodeId, set: { at: row.at, body: row.body } })
}

export async function readClients(): Promise<ClientRow[]> {
  if (machinesAtController()) return gameRows('aoe_clients', aoeClients)
  return db.select().from(aoeClients)
}

/** The game's row, made if there is none, with `cols` written either way. */
export async function putGame(key: string, cols: GameColumns): Promise<void> {
  await db
    .insert(aoeGames)
    .values({ key, ...cols })
    .onConflictDoUpdate({ target: aoeGames.key, set: { ...cols, updatedAt: new Date() } })
}

export async function getGame(key: string): Promise<GameRow | undefined> {
  if (machinesAtController()) {
    const [row] = await gameRows('aoe_games', aoeGames, { only: { column: 'key', value: key } })
    return row
  }
  const [row] = await db.select().from(aoeGames).where(eq(aoeGames.key, key))
  return row
}

/** The newest games, without their lobbies (a lobby carries the whole map). */
export async function listGames(limit: number) {
  if (machinesAtController()) {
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
  return db
    .select({
      key: aoeGames.key,
      nodeId: aoeGames.nodeId,
      startedAt: aoeGames.startedAt,
      endedAt: aoeGames.endedAt,
      updatedAt: aoeGames.updatedAt,
      status: aoeGames.status,
      summary: aoeGames.summary,
      ops: aoeGames.ops,
    })
    .from(aoeGames)
    .orderBy(desc(sql`coalesce(${aoeGames.startedAt}, ${aoeGames.updatedAt})`))
    .limit(limit)
}

/**
 * One batch of a game's operations. A batch that starts at 0 is the game
 * sent again from its beginning: what was kept of it goes first, so a
 * second sending with other batch boundaries leaves no stale rows.
 */
export async function putOps(key: string, first: number, ops: unknown[]): Promise<void> {
  const save = (executor: Executor) =>
    executor
      .insert(aoeOps)
      .values({ key, first, count: ops.length, ops })
      .onConflictDoUpdate({ target: [aoeOps.key, aoeOps.first], set: { count: ops.length, ops } })
  if (first === 0) {
    await db.transaction(async (tx) => {
      await tx.delete(aoeOps).where(eq(aoeOps.key, key))
      await save(tx)
    })
  } else {
    await save(db)
  }
}

/** Every operation of a game, in order. */
export async function opsOf(key: string): Promise<unknown[]> {
  if (machinesAtController()) {
    const rows = await gameRows('aoe_ops', aoeOps, { only: { column: 'key', value: key } })
    return rows.sort((a, b) => a.first - b.first).flatMap((r) => r.ops)
  }
  const rows = await db
    .select({ ops: aoeOps.ops })
    .from(aoeOps)
    .where(eq(aoeOps.key, key))
    .orderBy(asc(aoeOps.first))
  return rows.flatMap((r) => r.ops)
}

/** Keep the newest `games` games; answers how many went. */
export async function prune(games: number): Promise<number> {
  const keep = (
    await db
      .select({ key: aoeGames.key })
      .from(aoeGames)
      .orderBy(desc(sql`coalesce(${aoeGames.startedAt}, ${aoeGames.updatedAt})`))
      .limit(games)
  ).map((r) => r.key)
  if (keep.length < games) return 0
  const gone = await db
    .delete(aoeGames)
    .where(notInArray(aoeGames.key, keep))
    .returning({ key: aoeGames.key })
  return gone.length
}

/**
 * What the tables hold, for the page's footer. From the controller, its
 * store's rows and bytes, as its `aoe.history` reports them.
 */
export async function sizes() {
  if (machinesAtController()) {
    const tables = ['aoe_clients', 'aoe_games', 'aoe_ops'] as const
    return Promise.all(
      tables.map(async (table) => {
        const { rows, bytes } = await gameSize(table)
        return { table, bytes, rows }
      }),
    )
  }
  const r = (await db.execute(sql`
    select c.relname as "table", pg_total_relation_size(c.oid)::bigint as bytes, coalesce(n_live_tup, 0)::bigint as rows
    from pg_class c left join pg_stat_user_tables s on s.relid = c.oid
    where c.relname in ('aoe_clients', 'aoe_games', 'aoe_ops') and relkind = 'r'`)) as unknown as {
    table: string
    bytes: number | string
    rows: number | string
  }[]
  return Array.from(r).map((x) => ({
    table: x.table,
    bytes: Number(x.bytes),
    rows: Number(x.rows),
  }))
}

export type NameRow = typeof aoeNames.$inferSelect

/** Every name the player taught. */
export async function taughtNames(): Promise<NameRow[]> {
  if (machinesAtController()) return gameRows('aoe_names', aoeNames)
  return db.select().from(aoeNames)
}

/** Teach one name; an empty name forgets it. */
export async function putName(kind: string, id: number, name: string): Promise<void> {
  if (name === '') {
    await db.delete(aoeNames).where(and(eq(aoeNames.kind, kind), eq(aoeNames.id, id)))
    return
  }
  await db
    .insert(aoeNames)
    .values({ kind, id, name })
    .onConflictDoUpdate({ target: [aoeNames.kind, aoeNames.id], set: { name, at: new Date() } })
}
