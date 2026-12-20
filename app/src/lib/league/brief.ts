import { type Catalogue, damageKind, mix } from './items'
import { type Objectives, objectives, RULES, type Side } from './objectives'
import type { LiveEvent, LivePlayer, LiveSummary } from './summary'

// One live game as a reader with seconds to spare wants it: the state that
// matters, the sums already done, the events in words, and only what moved
// since the reader last looked. Pure. The League MCP tools are the
// controller's since 6.9.5 (agent/src/service/web/mcp/); this is the shape
// they were recorded against, and core/league/track.ts reads its `Change`.
//
// Everything here is on the player's own screen or scoreboard. Nothing is
// inferred about what the game hides: no enemy cooldowns, no enemy gold
// beyond the price of the items in their bags, no positions.

/** One thing the tracker saw happen between two reads (core/league/track.ts). */
export type Change = { t: number; text: string }

const clock = (secs: number): string => {
  const t = Math.max(0, Math.floor(secs))
  return `${String(Math.floor(t / 60))}:${String(t % 60).padStart(2, '0')}`
}
const signed = (n: number): string => `${n >= 0 ? '+' : ''}${String(Math.round(n))}`
const short = (riotId: string): string => riotId.split('#')[0] ?? riotId
const ROLE: Record<string, string> = {
  TOP: 'top',
  JUNGLE: 'jungle',
  MIDDLE: 'mid',
  BOTTOM: 'bot',
  UTILITY: 'support',
}
const role = (p: LivePlayer): string | null =>
  p.position === null ? null : (ROLE[p.position] ?? null)

function row(p: LivePlayer, kinds: Record<string, string[]>, cat: Catalogue | null) {
  const kind = cat === null ? null : damageKind(mix(cat, p.items))
  return {
    champion: p.champion,
    ...(role(p) === null ? {} : { role: role(p) }),
    ...(kinds[p.champion] === undefined ? {} : { type: kinds[p.champion]?.join('/') }),
    level: p.level,
    kda: `${String(p.kills)}/${String(p.deaths)}/${String(p.assists)}`,
    cs: p.cs,
    items: p.items
      .filter((i) => i.price > 0 || i.slot < 6)
      .map((i) => (i.count > 1 ? `${i.name} x${String(i.count)}` : i.name)),
    itemValue: p.itemGold,
    ...(kind === null ? {} : { builds: kind }),
    spells: p.spells,
    ...(p.isDead ? { deadFor: Math.ceil(p.respawn ?? 0) } : {}),
  }
}

/** The events in words, by champion rather than by account. */
export function eventLine(e: LiveEvent, champ: (name: string) => string): string | null {
  const d = e.detail
  const who = typeof d.KillerName === 'string' ? champ(d.KillerName) : null
  const helpers = Array.isArray(d.Assisters) && d.Assisters.length > 0
  const withWhom = helpers
    ? ` with ${(d.Assisters as unknown[]).map((x) => champ(String(x))).join(', ')}`
    : ''
  const stolen = d.Stolen === 'True' || d.Stolen === true ? ' (stolen)' : ''
  switch (e.name) {
    case 'ChampionKill':
      return `${who ?? '?'} killed ${champ(String(d.VictimName))}${withWhom}`
    case 'Multikill':
      return `${who ?? '?'} multikill x${String(d.KillStreak)}`
    case 'Ace':
      return `Ace by ${String(d.AcingTeam)}`
    case 'FirstBlood':
      return `First blood: ${champ(String(d.Recipient))}`
    case 'TurretKilled':
    case 'InhibKilled': {
      const m = /_T(Order|Chaos)_(L[012])_(P[1-5])/.exec(String(d.TurretKilled ?? d.InhibKilled))
      const lane = m === null ? '' : { L0: 'bot', L1: 'mid', L2: 'top' }[m[2] as 'L0']
      const which =
        m === null
          ? ''
          : { P3: 'outer', P2: 'inner', P1: 'inhibitor', P4: 'nexus', P5: 'nexus' }[m[3] as 'P1']
      const whose = m === null ? '' : m[1] === 'Order' ? 'ORDER' : 'CHAOS'
      return e.name === 'TurretKilled'
        ? `${who ?? 'Minions'} took ${whose}'s ${lane} ${which} tower`
        : `${who ?? 'Minions'} took ${whose}'s ${lane} inhibitor`
    }
    case 'DragonKill':
      return `${who ?? '?'} took the ${String(d.DragonType)} dragon${withWhom}${stolen}`
    case 'HordeKill':
      return `${who ?? '?'} took a Voidgrub${stolen}`
    case 'HeraldKill':
      return `${who ?? '?'} took the Rift Herald${stolen}`
    case 'BaronKill':
      return `${who ?? '?'} took Baron${withWhom}${stolen}`
    case 'InhibRespawned':
      return 'An inhibitor respawned'
    case 'GameEnd':
      return `Game over: ${String(d.Result)}`
    default:
      return null
  }
}

export type BriefInput = {
  live: LiveSummary
  /** The raw body, for the active player's abilities and runes. */
  raw: unknown
  /** Champion name → its classes ("mage", "tank"…), from the client's list. */
  kinds: Record<string, string[]>
  cat: Catalogue | null
  /** What the tracker logged this game (purchases, level-ups). */
  changes: Change[]
  /** The reader's last `cursor`: only what happened after it is "new". */
  since: number | null
  /** Seconds of events to show a reader with no cursor. */
  window?: number
}

export function brief(input: BriefInput) {
  const { live, kinds, cat } = input
  const now = live.gameTime
  const players = Object.values(live.teams).flatMap((t) => t.players)
  const me = players.find((p) => p.riotId === live.me.riotId) ?? null
  const mine = (live.me.team ?? 'ORDER') as Side
  const theirs: Side = mine === 'ORDER' ? 'CHAOS' : 'ORDER'
  const allies = live.teams[mine]?.players ?? []
  const enemies = live.teams[theirs]?.players ?? []

  const byName = new Map(players.map((p) => [short(p.riotId), p]))
  const champ = (name: string): string => {
    const p = byName.get(short(name))
    if (p === undefined) return name.startsWith('Turret') ? 'a tower' : name
    return p.riotId === live.me.riotId ? `${p.champion} (you)` : p.champion
  }
  const sideOf = (name: string): Side | null =>
    (byName.get(short(name))?.team as Side | undefined) ?? null

  const obj: Objectives = objectives(live.events, now, sideOf)
  const team = (side: Side, list: LivePlayer[]) => ({
    side,
    kills: live.teams[side]?.kills ?? 0,
    itemValue: live.teams[side]?.itemGold ?? 0,
    levels: list.reduce((t, p) => t + (p.level ?? 0), 0),
    alive: list.filter((p) => !p.isDead).length,
    towers: obj.sides[side].towers,
    inhibitors: obj.sides[side].inhibitors,
    dragons: obj.sides[side].dragons,
    ...(obj.sides[side].soul === null ? {} : { soul: obj.sides[side].soul }),
    grubs: obj.sides[side].grubs,
    heralds: obj.sides[side].heralds,
    barons: obj.sides[side].barons,
    ...(obj.sides[side].towersLost.length > 0 ? { towersLost: obj.sides[side].towersLost } : {}),
  })
  const us = team(mine, allies)
  const them = team(theirs, enemies)

  // The enemy who matters most: the most gold in items, then levels and kills.
  const threat = [...enemies].sort((a, b) => score(b) - score(a))[0]
  const opponent =
    me === null || me.position === null
      ? null
      : (enemies.find((p) => p.position === me.position) ?? null)

  const ap = (input.raw as { activePlayer?: Record<string, unknown> } | null)?.activePlayer ?? {}
  const abilities = Object.fromEntries(
    Object.entries((ap.abilities ?? {}) as Record<string, { abilityLevel?: unknown }>)
      .filter(([, v]) => typeof v?.abilityLevel === 'number')
      .map(([k, v]) => [k, v.abilityLevel as number]),
  )
  const st = live.me.stats as Record<string, number | undefined>
  const r = (v: number | undefined) => (v === undefined ? null : Math.round(v))

  const from = input.since ?? Math.max(0, now - (input.window ?? 30))
  const lines = [
    ...live.events
      .filter((e) => e.time > from)
      .flatMap((e) => {
        const text = eventLine(e, champ)
        return text === null ? [] : [{ t: e.time, text }]
      }),
    ...input.changes.filter((c) => c.t > from),
  ].sort((a, b) => a.t - b.t)

  const minutes = Math.max(now / 60, 1 / 60)
  return {
    game: { mode: live.mode, clock: clock(now), side: mine, rules: `season ${RULES.season}` },
    /** Pass this back as `since` to get only what happened after this read. */
    cursor: Math.floor(now),
    alerts: alerts({
      now,
      obj,
      mine,
      me,
      gold: live.me.gold,
      us,
      them,
      opposed: enemies.length > 0,
    }),
    you:
      me === null
        ? null
        : {
            ...row(me, kinds, cat),
            gold: live.me.gold === null ? null : Math.floor(live.me.gold),
            csPerMin: Number((me.cs / minutes).toFixed(1)),
            wardScore: Math.round(me.wardScore),
            health: `${String(r(st.currentHealth))}/${String(r(st.maxHealth))}`,
            ...(st.resourceMax
              ? { resource: `${String(r(st.resourceValue))}/${String(r(st.resourceMax))}` }
              : {}),
            abilities,
            keystone: me.keystone,
            stats: {
              attackDamage: r(st.attackDamage),
              abilityPower: r(st.abilityPower),
              armor: r(st.armor),
              magicResist: r(st.magicResist),
              attackSpeed: st.attackSpeed === undefined ? null : Number(st.attackSpeed.toFixed(2)),
              moveSpeed: r(st.moveSpeed),
              abilityHaste: r(st.abilityHaste),
            },
          },
    ...(opponent === null || me === null
      ? {}
      : {
          lane: {
            against: opponent.champion,
            level: signed((me.level ?? 0) - (opponent.level ?? 0)),
            cs: signed(me.cs - opponent.cs),
            itemValue: signed(me.itemGold - opponent.itemGold),
          },
        }),
    score: {
      yours: us,
      theirs: them,
      lead: {
        itemValue: signed(us.itemValue - them.itemValue),
        kills: signed(us.kills - them.kills),
        towers: signed(us.towers - them.towers),
        levels: signed(us.levels - them.levels),
      },
    },
    ...(threat === undefined
      ? {}
      : {
          threat: {
            champion: threat.champion,
            why: `${String(threat.kills)}/${String(threat.deaths)}/${String(threat.assists)}, level ${String(threat.level)}, ${String(threat.itemGold)} in items (${signed(threat.itemGold - average(enemies))} on their average)`,
          },
        }),
    allies: allies.filter((p) => p !== me).map((p) => row(p, kinds, cat)),
    enemies: enemies.map((p) => row(p, kinds, cat)),
    objectives: {
      timers: obj.timers.map((t) => ({
        what: t.what,
        ...(t.state === 'in'
          ? { at: clock(t.at ?? 0), in: t.in }
          : t.state === 'up'
            ? { up: true }
            : { gone: true }),
        ...(t.note === undefined ? {} : { note: t.note }),
      })),
      ...(obj.buffs.length > 0
        ? {
            buffs: obj.buffs.map((b) => ({
              team: b.side === mine ? 'yours' : 'theirs',
              what: b.what,
              left: Math.round(b.left),
            })),
          }
        : {}),
      ...(obj.inhibitorsDown.length > 0
        ? {
            inhibitorsDown: obj.inhibitorsDown.map((i) => ({
              team: i.side === mine ? 'yours' : 'theirs',
              lane: i.lane,
              backIn: Math.round(i.backIn),
            })),
          }
        : {}),
    },
    happened: {
      since: clock(from),
      events: lines.map((l) => `${clock(l.t)} ${l.text}`),
    },
  }
}

const score = (p: LivePlayer): number =>
  p.itemGold + (p.level ?? 0) * 300 + p.kills * 150 - p.deaths * 100

const average = (list: LivePlayer[]): number =>
  list.length === 0 ? 0 : list.reduce((t, p) => t + p.itemGold, 0) / list.length

/** What is worth saying before anything else. Only what the game itself shows. */
function alerts(x: {
  now: number
  obj: Objectives
  mine: Side
  me: LivePlayer | null
  gold: number | null
  us: { alive: number }
  them: { alive: number }
  /** False in a game with no other team (practice tool): no numbers to compare. */
  opposed: boolean
}): string[] {
  const out: string[] = []
  for (const t of x.obj.timers) {
    if (t.state === 'in' && t.in !== null && t.in <= 75) {
      out.push(`${t.what} spawns in ${String(t.in)}s${t.note === undefined ? '' : ` (${t.note})`}`)
    }
    if (t.state === 'up' && t.at !== null && x.now - t.at < 45) out.push(`${t.what} just spawned`)
  }
  for (const b of x.obj.buffs) {
    out.push(
      `${b.side === x.mine ? 'Your team has' : 'The enemy has'} ${b.what} for ${String(Math.round(b.left))}s more`,
    )
  }
  if (x.me?.isDead) out.push(`You are dead for ${String(Math.ceil(x.me.respawn ?? 0))}s`)
  if (x.opposed && x.them.alive < x.us.alive && x.them.alive <= 3) {
    out.push(`Numbers: ${String(x.us.alive)} of yours alive against ${String(x.them.alive)}`)
  }
  if (x.opposed && x.us.alive < x.them.alive && x.us.alive <= 3) {
    out.push(`Outnumbered: ${String(x.us.alive)} of yours alive against ${String(x.them.alive)}`)
  }
  if (x.gold !== null && x.gold >= 1300)
    out.push(`You hold ${String(Math.floor(x.gold))} gold unspent`)
  return out
}
