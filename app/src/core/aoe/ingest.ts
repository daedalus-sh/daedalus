// The Age of Empires frames the controller hands over (`nodes.aoe`;
// agent/src/node/aoe/), into the three tables (host/schema.ts) and, for the
// games being read now, into memory for the live page.
//
// A game arrives as a `game` frame (the lobby), `ops` frames (batches of
// its operations, numbered from 0) and `status` frames (where the reading
// stands). The machine sends a game again from its beginning whenever its
// link reconnects and once more when the game ends (what a ranked game held
// back goes then), so a batch that starts at 0 replaces what was kept.
// Nothing is thinned: every operation the machine sent is stored.
//
// One frame at a time, in arrival order (`chain`). A backlog past
// `MAX_BACKLOG` drops frames rather than grow — the machine sends the game
// again on its next connection.

import type { AoeFrame } from '../../host/controller/generated'
import { machinesAtController } from '../../host/machines-door'
import { analyse, type Lobby, type Op, summarise } from '../../lib/aoe/analysis'

export const GAMES_KEPT = 500
/** Games whose operations stay in memory: the live one and the last opened. */
const IN_MEMORY = 4
const SUMMARY_EVERY_MS = 15_000
const MAX_BACKLOG = 2_000

export type Client = { at: string; body: Record<string, unknown> | null }
export type Status = {
  live: boolean
  ended: boolean
  clock: number
  ops: number
  bytes: number
  holding: boolean
  lost: string | null
}
export type Held = {
  key: string
  nodeId: string | null
  lobby: Lobby | null
  status: Status | null
  ops: Op[]
  /** When a frame of it last arrived; 0 for a game only read from the table. */
  heardAt: number
  summarisedAt: number
}

const SLOT = Symbol.for('daedalus.aoe')
type Slot = {
  clients: Map<string, Client>
  games: Map<string, Held>
  chain: Promise<void>
  backlog: number
  hydrated: Promise<void> | null
}
const holder = globalThis as unknown as Record<symbol, Slot | undefined>
function slot(): Slot {
  let s = holder[SLOT]
  if (s === undefined) {
    s = {
      clients: new Map(),
      games: new Map(),
      chain: Promise.resolve(),
      backlog: 0,
      hydrated: null,
    }
    holder[SLOT] = s
  }
  return s
}

async function repo() {
  return import('../../lib/repo/aoe')
}

/** Take one frame (host/controller/client.ts calls this per event). Never throws. */
export function ingest(id: string, frame: AoeFrame): void {
  const s = slot()
  if (s.backlog >= MAX_BACKLOG) return
  s.backlog++
  s.chain = s.chain
    .then(() => handle(id, frame))
    .catch((err: unknown) =>
      console.warn(`aoe: a ${frame.kind} frame of ${id} was not kept: ${String(err)}`),
    )
    .finally(() => {
      s.backlog--
    })
}

/**
 * A game with its operations, from memory or the tables; undefined when
 * there is no such game. The newest `IN_MEMORY` asked for stay in memory.
 */
export async function held(key: string): Promise<Held | undefined> {
  const s = slot()
  let g = s.games.get(key)
  if (g === undefined) {
    const r = await repo()
    const row = await r.getGame(key)
    if (row === undefined) return undefined
    g = {
      key,
      nodeId: row.nodeId,
      lobby: row.lobby as Lobby | null,
      status: row.status as Status | null,
      ops: (await r.opsOf(key)) as Op[],
      heardAt: 0,
      summarisedAt: 0,
    }
  }
  // Newest last; the oldest goes when there are too many.
  s.games.delete(key)
  s.games.set(key, g)
  for (const old of s.games.keys()) {
    if (s.games.size <= IN_MEMORY) break
    s.games.delete(old)
  }
  return g
}

// Ranked games withhold opponents' operations until the final replay.
// Original indices can skip, but a reset must actually begin at zero.
export function validBatch(first: number, ops: Op[]): boolean {
  if (ops[0]?.i !== first || !Number.isInteger(first) || first < 0) return false
  let prior = -1
  for (const op of ops) {
    if (!Number.isInteger(op?.i) || op.i <= prior || op.i >= 2_147_483_647) return false
    prior = op.i
  }
  return true
}

/** A frame into memory alone, the game read from the tables the first time. */
async function remember(
  key: string,
  kind: string,
  body: Record<string, unknown>,
  id: string,
): Promise<void> {
  const g = await held(key)
  if (g === undefined) return
  g.heardAt = Date.now()
  if (kind === 'game') {
    g.lobby = body as unknown as Lobby
    g.nodeId = id
  } else if (kind === 'status') {
    g.status = body as unknown as Status
  } else if (kind === 'ops') {
    const first = typeof body.first === 'number' ? body.first : null
    const ops = Array.isArray(body.ops) ? (body.ops as Op[]) : null
    if (first === null || ops === null || !validBatch(first, ops)) return
    if (first === 0) g.ops = ops
    else g.ops = [...g.ops.filter((op) => op.i < first), ...ops]
  }
}

async function handle(id: string, f: AoeFrame): Promise<void> {
  const r = await repo()
  const s = slot()
  const body = (typeof f.body === 'object' && f.body !== null ? f.body : null) as Record<
    string,
    unknown
  > | null

  if (f.kind === 'client') {
    s.clients.set(id, { at: f.at, body })
    if (!machinesAtController()) await r.putClient({ nodeId: id, at: new Date(f.at), body })
    return
  }
  if (f.key === '' || body === null) return
  // Once the controller owns the machines (wave 6.3.4) it keeps the game
  // tables (agent/src/service/web/games.rs): memory only here.
  if (machinesAtController()) return remember(f.key, f.kind, body, id)

  if (f.kind === 'game') {
    const lobby = body as unknown as Lobby
    const startedAt = typeof lobby.startedAt === 'number' ? new Date(lobby.startedAt * 1000) : null
    await r.putGame(f.key, { nodeId: id, lobby: body, ...(startedAt ? { startedAt } : {}) })
    const g = await held(f.key)
    if (g !== undefined) {
      g.lobby = lobby
      g.nodeId = id
      g.heardAt = Date.now()
    }
    return
  }

  if (f.kind === 'ops') {
    const first = typeof body.first === 'number' ? body.first : null
    const ops = Array.isArray(body.ops) ? (body.ops as Op[]) : null
    if (first === null || ops === null || !validBatch(first, ops)) return
    // The game's row first: a batch can outrun its `game` frame's write.
    if ((await r.getGame(f.key)) === undefined) await r.putGame(f.key, { nodeId: id })
    const g = await held(f.key)
    await r.putOps(f.key, first, ops)
    if (g === undefined) return
    // On a nonzero replay Postgres replaces only the matching row. Reload
    // that rare case so later persisted batches stay visible in memory too.
    if (first === 0) g.ops = ops
    else if ((g.ops.at(-1)?.i ?? -1) >= first) g.ops = (await r.opsOf(f.key)) as Op[]
    else g.ops.push(...ops)
    g.heardAt = Date.now()
    return
  }

  if (f.kind === 'status') {
    const g = await held(f.key)
    if (g === undefined) return
    const status = body as unknown as Status
    g.status = status
    g.heardAt = Date.now()
    const now = Date.now()
    const over = status.ended || !status.live
    const cols: Parameters<typeof r.putGame>[1] = { status: body, ops: g.ops.length }
    if (g.lobby !== null && (over || now - g.summarisedAt >= SUMMARY_EVERY_MS)) {
      g.summarisedAt = now
      const names = await (await import('./catalogue')).names()
      const a = analyse(g.lobby, g.ops, names)
      cols.summary = summarise(g.lobby, a, names)
      if (over && typeof g.lobby.startedAt === 'number') {
        // The game's own clock runs at its speed: 1.5 game seconds a second.
        const speed = Number(g.lobby.settings.speed) || 1
        cols.endedAt = new Date(g.lobby.startedAt * 1000 + a.clock / speed)
      }
    }
    await r.putGame(f.key, cols)
    if (status.ended) {
      const gone = await r.prune(GAMES_KEPT)
      if (gone > 0) console.info(`aoe: kept the newest ${GAMES_KEPT} games; ${gone} went`)
    }
  }
}

/** Every machine's reader as it last described itself; from the table after a start. */
export async function clients(): Promise<Map<string, Client>> {
  const s = slot()
  s.hydrated ??= (async () => {
    for (const row of await (await repo()).readClients()) {
      if (!s.clients.has(row.nodeId)) {
        s.clients.set(row.nodeId, {
          at: row.at.toISOString(),
          body: row.body as Record<string, unknown> | null,
        })
      }
    }
  })()
  try {
    await s.hydrated
  } catch (e) {
    s.hydrated = null
    throw e
  }
  return s.clients
}
