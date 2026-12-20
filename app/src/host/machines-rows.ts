import { type Column, getTableColumns, type Table } from 'drizzle-orm'
import type { MachineRowsTable } from './controller/generated'

// Wave 6.3.5: once the controller owns the machines (`machinesAtController`,
// host/machines-door.ts), the app reads their rows from it, never from
// Postgres. `nodes`, `runners` and `runner_jobs` there are the controller's
// passive copy, and with replication stopped (`fleet.daedalus.
// machinesPassive = false`) that copy stands still. The controller's
// `machines.rows` answers the registry's rows as the images the copy is fed
// (`to_jsonb(row)`: Postgres column names, timestamps as text); this turns
// each into the row Drizzle would have read, by the table's own columns
// (`getTableColumns`), so every repository read keeps its shape. The
// repository functions filter and order them as their SQL did. Removed with
// the tables in 6.3.6.

/** A column's value as its driver mapping reads it: jsonb as it stands (already parsed), null as null. */
function fromColumn(column: Column, value: unknown): unknown {
  if (value === null || value === undefined) return null
  if (column.columnType === 'PgJsonb' || column.columnType === 'PgJson') return value
  return column.mapFromDriverValue(value)
}

/** One image, by column name, as the table's row (by property name). A column the image lacks reads null. */
export function fromImage<T extends Table>(
  table: T,
  image: Record<string, unknown>,
): T['$inferSelect'] {
  const out: Record<string, unknown> = {}
  for (const [key, column] of Object.entries(getTableColumns(table) as Record<string, Column>)) {
    out[key] = fromColumn(column, image[column.name])
  }
  return out as T['$inferSelect']
}

/** Every row of `name` the controller holds, as `table`'s rows; throws when it refuses. */
export async function controllerRows<T extends Table>(
  name: MachineRowsTable,
  table: T,
): Promise<T['$inferSelect'][]> {
  const { makeCtx } = await import('../core/ctx')
  const ctx = await makeCtx()
  const { rows } = await ctx.controller.call('machines.rows', { table: name })
  return rows.map((image) => fromImage(table, image))
}

// ── The game tables (6.3.5, continued) ───────────────────────────────────────
//
// The game loop's seven tables (league_latest, league_games, league_frames,
// aoe_clients, aoe_games, aoe_ops, aoe_names) are the controller's too while
// it owns the machines, and their copy in Postgres stands still once
// replication stops. The Gaming tab's first paint (modules/gaming/data/,
// through core/league/read.ts and core/aoe/read.ts) reads them here then
// (lib/repo/league.ts, lib/repo/aoe.ts): a game's rows by its id or key,
// a list without its large bodies, and each table's size as the
// controller's `league.history` and `aoe.history` count it.

/**
 * core/ctx, imported lazily as `controllerRows` does, and once: the three
 * `sizes()` reads asked at once share one promise.
 */
let ctxModule: Promise<typeof import('../core/ctx')> | undefined
const core = () => (ctxModule ??= import('../core/ctx'))

export type GameTable = Exclude<MachineRowsTable, 'nodes' | 'runners' | 'runner_jobs'>

export type GameAsk = {
  /** Only the rows whose column holds this value. */
  only?: { column: string; value: string | number }
  /** Columns answered as `true` (the row holds one) or null instead of their value. */
  omit?: string[]
}

/** A game table's row images as the controller holds them; throws when it refuses. */
export async function gameImages(
  name: GameTable,
  ask: GameAsk = {},
): Promise<Record<string, unknown>[]> {
  const ctx = await (await core()).makeCtx()
  const { rows } = await ctx.controller.call('machines.rows', { table: name, ...ask })
  return rows
}

/** A game table's rows as `table`'s rows. */
export async function gameRows<T extends Table>(
  name: GameTable,
  table: T,
  ask: GameAsk = {},
): Promise<T['$inferSelect'][]> {
  return (await gameImages(name, ask)).map((image) => fromImage(table, image))
}

/** A game table's size: its rows, and the bytes of their images in the controller's store. */
export async function gameSize(name: GameTable): Promise<{ rows: number; bytes: number }> {
  const ctx = await (await core()).makeCtx()
  const { size } = await ctx.controller.call('machines.rows', { table: name, sizeOnly: true })
  if (size === undefined) throw new Error(`machines.rows: no size for ${name}`)
  return size
}

/** Newest first by `coalesce(started_at, updated_at)`, as the lists' SQL orders them. */
export function newestFirst<R extends { startedAt: Date | null; updatedAt: Date }>(rows: R[]): R[] {
  const at = (r: R) => (r.startedAt ?? r.updatedAt).getTime()
  return [...rows].sort((a, b) => at(b) - at(a))
}
