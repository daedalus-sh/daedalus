// The League frames the controller hands over (`nodes.league`, one per key
// that moved on a machine; agent/src/node/league/), kept in memory for the
// live page: each machine's newest frame of every key. The controller
// stores the games and their frames (agent/src/service/web/games.rs); since
// wave 6.3.6 the app has no tables of its own for them.
//
// One frame at a time, in arrival order (`chain`). A backlog past
// `MAX_BACKLOG` drops frames rather than grow — the machine pushes every key
// again within minutes.

import type { LeagueFrame } from '../../host/controller/generated'
import { LIVE_KEY } from '../../lib/league/summary'

/** The controller's retention, as the page states it (agent/src/service/web/games/league.rs). */
export const FRAME_GAMES = 3
export const GAMES_KEPT = 200
const MAX_BACKLOG = 2_000

export type Latest = { kind: string; key: string; seq: number; at: string; body: unknown }

type NodeState = { latest: Map<string, Latest> }

const SLOT = Symbol.for('daedalus.league')
type Slot = {
  nodes: Map<string, NodeState>
  chain: Promise<void>
  backlog: number
  hydrated: Promise<void> | null
}
const holder = globalThis as unknown as Record<symbol, Slot | undefined>
function slot(): Slot {
  let s = holder[SLOT]
  if (s === undefined) {
    s = { nodes: new Map(), chain: Promise.resolve(), backlog: 0, hydrated: null }
    holder[SLOT] = s
  }
  return s
}

const slotKey = (kind: string, key: string) => `${kind}\u0000${key}`

function state(id: string): NodeState {
  const s = slot()
  let st = s.nodes.get(id)
  if (st === undefined) {
    st = { latest: new Map() }
    s.nodes.set(id, st)
  }
  return st
}

/** Take one frame (host/controller/client.ts calls this per event). Never throws. */
export function ingest(id: string, frame: LeagueFrame): void {
  const s = slot()
  if (s.backlog >= MAX_BACKLOG) return
  s.backlog++
  s.chain = s.chain
    .then(() => handle(id, frame))
    .catch((err: unknown) =>
      console.warn(
        `league: a frame of ${id} (${frame.key || frame.kind}) was not kept: ${String(err)}`,
      ),
    )
    .finally(() => {
      s.backlog--
    })
}

async function handle(id: string, f: LeagueFrame): Promise<void> {
  state(id).latest.set(slotKey(f.kind, f.key), {
    kind: f.kind,
    key: f.key,
    seq: f.seq,
    at: f.at,
    body: f.body,
  })
  if (f.kind === 'live') (await import('./track')).observe(id, f.body)
}

/**
 * Every machine's newest frames, from memory — filled from league_latest the
 * first time after a start, so the page has the last picture before any
 * machine has pushed again.
 */
export async function latest(): Promise<Map<string, Map<string, Latest>>> {
  const s = slot()
  // One load, shared: a second caller waits for it rather than reading an empty map.
  s.hydrated ??= (async () => {
    const rows = await (await import('../../lib/repo/league')).readLatest()
    for (const row of rows) {
      const st = state(row.nodeId)
      const k = slotKey(row.kind, row.key)
      if (!st.latest.has(k)) {
        st.latest.set(k, {
          kind: row.kind,
          key: row.key,
          seq: row.seq,
          at: row.at.toISOString(),
          body: row.body,
        })
      }
    }
  })()
  try {
    await s.hydrated
  } catch (e) {
    s.hydrated = null // try again on the next read
    throw e
  }
  return new Map([...s.nodes].map(([id, st]) => [id, st.latest]))
}

export { LIVE_KEY }
