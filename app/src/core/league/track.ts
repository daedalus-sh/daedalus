// What changed in the live game between two frames that the game's own event
// feed does not say: who bought what, who reached a level that matters. Kept
// in memory per machine for the game being played, so a reader of the live
// brief (lib/league/brief.ts) can ask for "what happened since I last
// looked". A new game, or a restart, starts an empty log.

import type { Change } from '../../lib/league/brief'
import { liveSummary } from '../../lib/league/summary'

/** The levels a reader wants to hear about: each one unlocks or ranks the ultimate. */
const LEVELS = new Set([6, 11, 16])
const MAX_LOG = 1_000

type Seen = { level: number; bag: Map<number, number> }
type Track = { t: number; seen: Map<string, Seen>; log: Change[] }

const SLOT = Symbol.for('daedalus.league.track')
const holder = globalThis as unknown as Record<symbol, Map<string, Track> | undefined>
function tracks(): Map<string, Track> {
  let m = holder[SLOT]
  if (m === undefined) {
    m = new Map()
    holder[SLOT] = m
  }
  return m
}

/** One live frame of a machine (core/league/ingest.ts calls this). Never throws. */
export function observe(node: string, body: unknown): void {
  try {
    const live = body === null ? null : liveSummary(body)
    if (live === null) return
    let tr = tracks().get(node)
    // The clock went back: another game.
    if (tr === undefined || live.gameTime < tr.t - 5) {
      tr = { t: live.gameTime, seen: new Map(), log: [] }
      tracks().set(node, tr)
    }
    tr.t = live.gameTime
    for (const p of Object.values(live.teams).flatMap((t) => t.players)) {
      const who = p.riotId === live.me.riotId ? `${p.champion} (you)` : p.champion
      const bag = new Map<number, number>()
      for (const i of p.items) bag.set(i.id, (bag.get(i.id) ?? 0) + i.count)
      const before = tr.seen.get(p.riotId)
      if (before !== undefined) {
        const bought = p.items
          .filter((i) => i.price > 0 && (bag.get(i.id) ?? 0) > (before.bag.get(i.id) ?? 0))
          .map((i) => i.name)
        if (bought.length > 0) {
          tr.log.push({
            t: live.gameTime,
            text: `${who} bought ${[...new Set(bought)].join(', ')}`,
          })
        }
        const level = p.level ?? 0
        if (level > before.level && LEVELS.has(level)) {
          tr.log.push({ t: live.gameTime, text: `${who} reached level ${String(level)}` })
        }
      }
      tr.seen.set(p.riotId, { level: p.level ?? 0, bag })
    }
    if (tr.log.length > MAX_LOG) tr.log.splice(0, tr.log.length - MAX_LOG)
  } catch (err) {
    console.warn(`league: a live frame of ${node} was not tracked: ${String(err)}`)
  }
}

/** What the tracker logged of the machine's current game, oldest first. */
export function changes(node: string): Change[] {
  return tracks().get(node)?.log ?? []
}
