import type { LiveEvent } from './summary'

// The map's objectives, out of the live game's own event feed: who took
// what, what is standing, and when the next one is due. Pure.
//
// The game shows every one of these timers on its own scoreboard; this only
// does the arithmetic so a reader does not have to. The spawn rules are the
// season's (2026: Atakhan gone, Baron back at twenty minutes) and they are
// the one thing here that a patch can make wrong — `RULES` is the whole of
// it, and the in-game scoreboard is the authority when the two disagree.

export const RULES = {
  season: '2026',
  dragon: { first: 5 * 60, respawn: 5 * 60, soulAt: 4 },
  elder: { afterSoul: 6 * 60, respawn: 6 * 60, buff: 150 },
  grubs: { spawn: 8 * 60, count: 3, gone: 14 * 60 + 45 },
  herald: { spawn: 15 * 60, gone: 19 * 60 + 45 },
  baron: { spawn: 20 * 60, respawn: 6 * 60, buff: 180 },
  inhibitor: { respawn: 5 * 60 },
} as const

export type Side = 'ORDER' | 'CHAOS'
const other = (s: Side): Side => (s === 'ORDER' ? 'CHAOS' : 'ORDER')

export type Structure = { side: Side; lane: 'top' | 'mid' | 'bot'; which: string }

export type SideObjectives = {
  towers: number
  /** The towers this side has LOST, by lane. */
  towersLost: string[]
  inhibitors: number
  dragons: string[]
  soul: string | null
  elders: number
  grubs: number
  heralds: number
  barons: number
}

export type Timer = {
  what: string
  /** `up`: on the map now. `in`: due at `at`. `gone`: will not come back. */
  state: 'up' | 'in' | 'gone'
  /** Game seconds it spawns (or spawned) at. */
  at: number | null
  /** Seconds from now, for a timer still to come. */
  in: number | null
  note?: string
}

export type Buff = { side: Side; what: 'Baron' | 'Elder'; left: number }

export type Objectives = {
  sides: Record<Side, SideObjectives>
  timers: Timer[]
  buffs: Buff[]
  /** Inhibitors down now, and when each is back. */
  inhibitorsDown: { side: Side; lane: string; backIn: number }[]
}

const LANES = { L0: 'bot', L1: 'mid', L2: 'top' } as const
const TOWER = { P3: 'outer', P2: 'inner', P1: 'inhibitor', P4: 'nexus', P5: 'nexus' } as const

/** "Turret_TOrder_L2_P3_…" → whose it was, which lane, which tower. */
export function structure(name: unknown): Structure | null {
  const m =
    typeof name === 'string'
      ? /^(?:Turret|Inhib)_T(Order|Chaos)_(L[012])_(P[1-5])/.exec(name)
      : null
  if (m === null) return null
  return {
    side: m[1] === 'Order' ? 'ORDER' : 'CHAOS',
    lane: LANES[m[2] as keyof typeof LANES],
    which: TOWER[m[3] as keyof typeof TOWER],
  }
}

const empty = (): SideObjectives => ({
  towers: 0,
  towersLost: [],
  inhibitors: 0,
  dragons: [],
  soul: null,
  elders: 0,
  grubs: 0,
  heralds: 0,
  barons: 0,
})

/**
 * The objectives at `now`, from the events up to it. `sideOf` names the team
 * of a player by the name an event gives (a turret or a minion has none).
 */
export function objectives(
  events: LiveEvent[],
  now: number,
  sideOf: (name: string) => Side | null,
): Objectives {
  const sides: Record<Side, SideObjectives> = { ORDER: empty(), CHAOS: empty() }
  const buffs: Buff[] = []
  const inhibitorsDown: Objectives['inhibitorsDown'] = []
  let lastDragon: number | null = null
  let soulAt: number | null = null
  let lastElder: number | null = null
  let lastBaron: number | null = null
  let heraldTaken = false
  let grubs = 0

  const killer = (e: LiveEvent): Side | null =>
    typeof e.detail.KillerName === 'string' ? sideOf(e.detail.KillerName) : null

  for (const e of events) {
    if (e.time > now) continue
    const by = killer(e)
    switch (e.name) {
      case 'TurretKilled':
      case 'InhibKilled': {
        const s = structure(e.detail.TurretKilled ?? e.detail.InhibKilled)
        if (s === null) break
        const taker = sides[other(s.side)]
        if (e.name === 'TurretKilled') {
          taker.towers++
          sides[s.side].towersLost.push(`${s.lane} ${s.which}`)
        } else {
          taker.inhibitors++
          const backIn = e.time + RULES.inhibitor.respawn - now
          if (backIn > 0) inhibitorsDown.push({ side: s.side, lane: s.lane, backIn })
        }
        break
      }
      case 'DragonKill': {
        const type = typeof e.detail.DragonType === 'string' ? e.detail.DragonType : '?'
        if (type === 'Elder') {
          lastElder = e.time
          if (by !== null) {
            sides[by].elders++
            const left = e.time + RULES.elder.buff - now
            if (left > 0) buffs.push({ side: by, what: 'Elder', left })
          }
          break
        }
        lastDragon = e.time
        if (by === null) break
        sides[by].dragons.push(type)
        if (sides[by].dragons.length === RULES.dragon.soulAt) {
          sides[by].soul = type
          soulAt = e.time
        }
        break
      }
      case 'HordeKill':
        grubs++
        if (by !== null) sides[by].grubs++
        break
      case 'HeraldKill':
        heraldTaken = true
        if (by !== null) sides[by].heralds++
        break
      case 'BaronKill': {
        lastBaron = e.time
        if (by === null) break
        sides[by].barons++
        const left = e.time + RULES.baron.buff - now
        if (left > 0) buffs.push({ side: by, what: 'Baron', left })
        break
      }
    }
  }

  const due = (what: string, at: number, note?: string): Timer =>
    at <= now
      ? { what, state: 'up', at, in: null, ...(note ? { note } : {}) }
      : { what, state: 'in', at, in: Math.round(at - now), ...(note ? { note } : {}) }
  const gone = (what: string, note: string): Timer => ({
    what,
    state: 'gone',
    at: null,
    in: null,
    note,
  })

  const timers: Timer[] = []
  if (soulAt === null) {
    const at = lastDragon === null ? RULES.dragon.first : lastDragon + RULES.dragon.respawn
    const lead = (['ORDER', 'CHAOS'] as const).find(
      (s) => sides[s].dragons.length === RULES.dragon.soulAt - 1,
    )
    timers.push(due('Dragon', at, lead === undefined ? undefined : `soul point for ${lead}`))
  } else {
    const at = lastElder === null ? soulAt + RULES.elder.afterSoul : lastElder + RULES.elder.respawn
    timers.push(due('Elder Dragon', at))
  }
  if (grubs >= RULES.grubs.count) timers.push(gone('Voidgrubs', 'all three taken'))
  else if (now >= RULES.grubs.gone) timers.push(gone('Voidgrubs', 'left the pit'))
  else
    timers.push(
      due(
        'Voidgrubs',
        RULES.grubs.spawn,
        grubs > 0 ? `${String(RULES.grubs.count - grubs)} left` : undefined,
      ),
    )
  if (heraldTaken) timers.push(gone('Rift Herald', 'taken'))
  else if (now >= RULES.herald.gone) timers.push(gone('Rift Herald', 'left for Baron'))
  else timers.push(due('Rift Herald', RULES.herald.spawn))
  timers.push(
    due('Baron', lastBaron === null ? RULES.baron.spawn : lastBaron + RULES.baron.respawn),
  )

  return { sides, timers, buffs, inhibitorsDown }
}
