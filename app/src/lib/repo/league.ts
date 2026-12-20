import { and, asc, desc, eq, inArray, notInArray, sql } from 'drizzle-orm'
import { db } from '../../host/db'
import { machinesAtController } from '../../host/machines-door'
import { fromImage, gameImages, gameRows, gameSize, newestFirst } from '../../host/machines-rows'
import { leagueFrames, leagueGames, leagueLatest } from '../../host/schema'

// The League tables' rows (host/schema.ts says what each keeps; core/league/
// decides what goes in and when). Once the controller owns the machines
// (`machinesAtController`) it keeps them, and the reads below ask it
// (host/machines-rows.ts), answering as their SQL did; nothing here writes
// them then (core/league/ingest.ts keeps memory only).

/** A game's large columns, left out of the list. */
const LARGE = ['champ_select', 'session', 'live', 'eog', 'detail', 'timeline']

export type LatestRow = typeof leagueLatest.$inferSelect
export type GameRow = typeof leagueGames.$inferSelect
export type FrameRow = typeof leagueFrames.$inferSelect
export type GameColumns = Partial<
  Pick<
    GameRow,
    | 'nodeId'
    | 'startedAt'
    | 'endedAt'
    | 'summary'
    | 'champSelect'
    | 'session'
    | 'live'
    | 'eog'
    | 'detail'
    | 'timeline'
  >
>

export async function putLatest(row: Omit<LatestRow, never>): Promise<void> {
  await db
    .insert(leagueLatest)
    .values(row)
    .onConflictDoUpdate({
      target: [leagueLatest.nodeId, leagueLatest.kind, leagueLatest.key],
      set: { seq: row.seq, at: row.at, body: row.body },
    })
}

export async function readLatest(): Promise<LatestRow[]> {
  if (machinesAtController()) return gameRows('league_latest', leagueLatest)
  return db.select().from(leagueLatest)
}

/** The game's row, made if there is none. */
export async function ensureGame(gameId: number, cols: GameColumns = {}): Promise<GameRow> {
  await db
    .insert(leagueGames)
    .values({ gameId, ...cols })
    .onConflictDoNothing()
  const [row] = await db.select().from(leagueGames).where(eq(leagueGames.gameId, gameId))
  if (row === undefined) throw new Error(`league: game ${String(gameId)} was not made`)
  return row
}

export async function updateGame(
  gameId: number,
  cols: GameColumns & { frames?: number },
): Promise<void> {
  await db
    .update(leagueGames)
    .set({ ...cols, updatedAt: new Date() })
    .where(eq(leagueGames.gameId, gameId))
}

export async function getGame(gameId: number): Promise<GameRow | undefined> {
  if (machinesAtController()) {
    const [row] = await gameRows('league_games', leagueGames, {
      only: { column: 'game_id', value: gameId },
    })
    return row
  }
  const [row] = await db.select().from(leagueGames).where(eq(leagueGames.gameId, gameId))
  return row
}

/** The newest games, without their large columns. */
export async function listGames(limit: number) {
  if (machinesAtController()) {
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
  return db
    .select({
      gameId: leagueGames.gameId,
      nodeId: leagueGames.nodeId,
      startedAt: leagueGames.startedAt,
      endedAt: leagueGames.endedAt,
      summary: leagueGames.summary,
      frames: leagueGames.frames,
      hasDetail: sql<boolean>`${leagueGames.detail} is not null`,
      hasTimeline: sql<boolean>`${leagueGames.timeline} is not null`,
      hasEog: sql<boolean>`${leagueGames.eog} is not null`,
    })
    .from(leagueGames)
    .orderBy(desc(sql`coalesce(${leagueGames.startedAt}, ${leagueGames.updatedAt})`))
    .limit(limit)
}

export async function nextFrame(gameId: number): Promise<number> {
  const [r] = await db
    .select({ n: sql<number | null>`max(${leagueFrames.n})` })
    .from(leagueFrames)
    .where(eq(leagueFrames.gameId, gameId))
  return (r?.n ?? -1) + 1
}

export async function insertFrames(rows: (typeof leagueFrames.$inferInsert)[]): Promise<void> {
  if (rows.length === 0) return
  await db.insert(leagueFrames).values(rows).onConflictDoNothing()
}

export async function framesOf(gameId: number, kind?: string, key?: string): Promise<FrameRow[]> {
  if (machinesAtController()) {
    const rows = await gameRows('league_frames', leagueFrames, {
      only: { column: 'game_id', value: gameId },
    })
    return rows
      .filter(
        (f) => (kind === undefined || f.kind === kind) && (key === undefined || f.key === key),
      )
      .sort((a, b) => a.n - b.n)
  }
  const where = [eq(leagueFrames.gameId, gameId)]
  if (kind !== undefined) where.push(eq(leagueFrames.kind, kind))
  if (key !== undefined) where.push(eq(leagueFrames.key, key))
  return db
    .select()
    .from(leagueFrames)
    .where(and(...where))
    .orderBy(asc(leagueFrames.n))
}

/**
 * How many frames each key of a game has. From the controller, a frame's
 * `body_bytes` is the `pg_column_size(body)` Postgres reported, or the one
 * the controller reckoned the same way (agent/src/service/web/games/
 * stored.rs); the keys go by kind and key, as its `league.match` lists them.
 */
export async function frameKeys(gameId: number) {
  if (machinesAtController()) {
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
  return db
    .select({
      kind: leagueFrames.kind,
      key: leagueFrames.key,
      count: sql<number>`count(*)::int`,
      bytes: sql<number>`sum(pg_column_size(${leagueFrames.body}))::int`,
    })
    .from(leagueFrames)
    .where(eq(leagueFrames.gameId, gameId))
    .groupBy(leagueFrames.kind, leagueFrames.key)
}

/**
 * Keep frames for the newest `frameGames` games that have any, and rows for
 * the newest `games` games; the rest go. Answers what went.
 */
export async function prune(
  frameGames: number,
  games: number,
): Promise<{ frames: number; games: number }> {
  const order = desc(sql`coalesce(${leagueGames.startedAt}, ${leagueGames.updatedAt})`)
  const withFrames = await db
    .select({ id: leagueGames.gameId })
    .from(leagueGames)
    .where(sql`${leagueGames.frames} > 0`)
    .orderBy(order)
  const dropFrames = withFrames.slice(frameGames).map((r) => r.id)
  let frames = 0
  if (dropFrames.length > 0) {
    const gone = await db
      .delete(leagueFrames)
      .where(inArray(leagueFrames.gameId, dropFrames))
      .returning({ n: leagueFrames.n })
    frames = gone.length
    await db.update(leagueGames).set({ frames: 0 }).where(inArray(leagueGames.gameId, dropFrames))
  }
  const keep = (
    await db.select({ id: leagueGames.gameId }).from(leagueGames).orderBy(order).limit(games)
  ).map((r) => r.id)
  const goneGames =
    keep.length < games
      ? []
      : await db
          .delete(leagueGames)
          .where(notInArray(leagueGames.gameId, keep))
          .returning({ id: leagueGames.gameId })
  return { frames, games: goneGames.length }
}

/**
 * What the tables hold, for the page's footer. From the controller, its
 * store's rows and bytes, as its `league.history` reports them.
 */
export async function sizes() {
  if (machinesAtController()) {
    const tables = ['league_latest', 'league_games', 'league_frames'] as const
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
    where c.relname in ('league_latest', 'league_games', 'league_frames') and relkind = 'r'`)) as unknown as {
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
