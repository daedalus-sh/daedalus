// The Age of Empires frames the controller hands over (`nodes.aoe`;
// agent/src/node/aoe/), kept in memory for the games being read now. The
// controller stores them (agent/src/service/web/games.rs); since wave 6.3.6
// the app has no tables of its own for them.
//
// A game arrives as a `game` frame (the lobby), `ops` frames (batches of
// its operations, numbered from 0) and `status` frames (where the reading
// stands). The machine sends a game again from its beginning whenever its
// link reconnects and once more when the game ends (what a ranked game held
// back goes then), so a batch that starts at 0 replaces what was kept.
//
// One frame at a time, in arrival order (`chain`). A backlog past
// `MAX_BACKLOG` drops frames rather than grow — the machine sends the game
// again on its next connection.

import type { AoeFrame } from '../../host/controller/generated'
import type { Lobby, Op } from '../../lib/aoe/analysis'

export const GAMES_KEPT = 500
/** Games whose operations stay in memory: the live one and the last opened. */
const IN_MEMORY = 4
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
  const s = slot()
  const body = (typeof f.body === 'object' && f.body !== null ? f.body : null) as Record<
    string,
    unknown
  > | null

  if (f.kind === 'client') {
    s.clients.set(id, { at: f.at, body })
    return
  }
  if (f.key === '' || body === null) return
  // The controller keeps the game tables (agent/src/service/web/games.rs,
  // since wave 6.3.4; the app's are gone since 6.3.6): memory only here.
  return remember(f.key, f.kind, body, id)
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
