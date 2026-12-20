// What the Age of Empires MCP answered with when the app served it (the
// controller does since 6.9.5, agent/src/service/web/mcp/): the analysis
// (analysis.ts) turned into the few things a reader beside the player needs,
// in words and small numbers. Pure: the game, its operations and the names
// come from the caller.
//
// Every figure says what it is. "queued" is clicks (a unit queued may have
// been cancelled), "placed" is a building's spot clicked; "created",
// "finished" and "made" come from the game's notices to the recording
// player, the only outcomes a recording carries; `objects` and `resources`
// are the game's own figures for every player, a few seconds old.

import {
  type AgeName,
  type Analysis,
  clockText,
  type Lobby,
  type Names,
  type Op,
  type PlayerLine,
} from './analysis'

const AGES: AgeName[] = ['feudal', 'castle', 'imperial']
const AGE_TECH: Record<AgeName, number> = { feudal: 101, castle: 102, imperial: 103 }
/** Research seconds when the tech tree did not load (the game's own values). */
const AGE_SECONDS: Record<AgeName, number> = { feudal: 130, castle: 160, imperial: 190 }
const AGE_WORD: Record<AgeName | 'dark', string> = {
  dark: 'Dark Age',
  feudal: 'Feudal Age',
  castle: 'Castle Age',
  imperial: 'Imperial Age',
}

/** The buildings whose first placement changes what a player can make. */
const TELLING = new Set([
  'Stable',
  'Archery Range',
  'Siege Workshop',
  'Castle',
  'Monastery',
  'Town Center',
  'Dock',
  'Barracks',
  'Krepost',
  'Donjon',
])

/** How far back "lately" looks, in game milliseconds. */
const LATELY = 180_000
/** A villager notice older than this, with nothing else on the Town Center, is idle time. */
const IDLE = 25_000
/** Resources held past these, by age, are worth spending. */
const BANKED: Record<AgeName | 'dark', number> = {
  dark: 800,
  feudal: 1200,
  castle: 2000,
  imperial: 3000,
}

const VILLAGER_NOTICE = /^(villager|aldeano|aldeana)\b.*(created|cread)/i

function ageOf(p: PlayerLine): AgeName | 'dark' {
  return [...AGES].reverse().find((a) => p.ages[a]?.reached !== undefined) ?? 'dark'
}

/** The age a player clicked and has not reached yet, with when it lands. */
function ageComing(
  p: PlayerLine,
  names: Names,
): { age: AgeName; clicked: number; arrives: number } | null {
  for (const age of AGES) {
    const mark = p.ages[age]
    if (mark?.clicked !== undefined && mark.reached === undefined) {
      const seconds = names.cost('tech', AGE_TECH[age])?.seconds || AGE_SECONDS[age]
      return { age, clicked: mark.clicked, arrives: mark.clicked + seconds * 1000 }
    }
  }
  return null
}

/** The figure `ms` ago in a player's series, for a change over that span. */
function figureAgo(p: PlayerLine, clock: number, ms: number) {
  const target = clock - ms
  let best: PlayerLine['series'][number] | undefined
  for (const s of p.series) {
    if (s.t <= target) best = s
    else break
  }
  return best
}

/** Units each player queued in the last `LATELY`, by name, most first. */
function queuedLately(ops: Op[], clock: number, names: Names): Map<number, Record<string, number>> {
  const out = new Map<number, Map<string, number>>()
  for (const op of ops) {
    if (op.k !== 'queue' || op.t < clock - LATELY || op.p === undefined) continue
    const id = typeof op.unit === 'number' ? op.unit : -1
    const name = names.unit(id) ?? `unit ${String(id)}`
    const n = typeof op.amount === 'number' ? op.amount : 1
    const mine = out.get(op.p) ?? new Map<string, number>()
    mine.set(name, (mine.get(name) ?? 0) + n)
    out.set(op.p, mine)
  }
  return new Map(
    [...out].map(([p, m]) => [p, Object.fromEntries([...m].sort((a, b) => b[1] - a[1]))]),
  )
}

const ages = (p: PlayerLine, names: Names) => {
  const out: Record<string, string> = {}
  for (const age of AGES) {
    const mark = p.ages[age]
    if (mark?.reached !== undefined) out[age] = clockText(mark.reached)
  }
  const coming = ageComing(p, names)
  if (coming !== null) {
    out[coming.age] =
      `clicked ${clockText(coming.clicked)}, arrives about ${clockText(coming.arrives)}`
  }
  return out
}

/** Buildings placed, by name: spots clicked, not buildings standing. */
function placed(a: Analysis, p: number): Record<string, number> {
  const out: Record<string, number> = {}
  for (const s of a.sites) if (s.p === p) out[s.name] = (out[s.name] ?? 0) + 1
  return out
}

function player(a: Analysis, p: PlayerLine, lately: Record<string, number>, names: Names) {
  const before = figureAgo(p, a.clock, 120_000)
  return {
    name: p.name,
    civ: p.civ,
    age: AGE_WORD[ageOf(p)],
    ages: ages(p, names),
    objects: p.state?.objects ?? null,
    resources: p.state?.resources ?? null,
    objectsTwoMinutesAgo: before?.objects ?? null,
    villagersQueued: p.villagersQueued,
    militaryQueued: p.militaryQueued,
    queuedLately: lately,
    queuedAll: Object.fromEntries(p.queued.slice(0, 12).map((q) => [q.name, q.count])),
    placed: placed(a, p.number),
    researched: p.researched.slice(-12).map((r) => `${clockText(r.t)} ${r.name}`),
    market: p.market,
    apm: p.apm,
    ...(p.resignedAt === undefined ? {} : { resigned: clockText(p.resignedAt) }),
  }
}

/** Who won, from the recording player's side, as far as the recording says. */
export function resultOf(
  players: { me: boolean; resigned: boolean; team?: number }[],
): 'win' | 'loss' | null {
  const me = players.find((p) => p.me)
  if (me === undefined) return null
  if (me.resigned) return 'loss'
  const others = players.filter((p) => !p.me)
  return others.length > 0 && others.every((p) => p.resigned) ? 'win' : null
}

export type BriefArgs = {
  lobby: Lobby
  analysis: Analysis
  ops: Op[]
  names: Names
  live: boolean
  holding: boolean
  /** The cursor of the previous answer (game ms): `happened` then holds only what is newer. */
  since: number | null
  /** Without `since`: how many game seconds back `happened` looks. */
  window: number
}

export function brief(x: BriefArgs) {
  const { lobby, analysis: a, ops, names } = x
  const me = a.players.find((p) => p.me) ?? null
  const team = (n: number) =>
    lobby.players.find((p) => p.player_number === n)?.resolved_team_id ?? 1
  const myTeam = me === null ? 1 : team(me.number)
  const allies = a.players.filter((p) => !p.me && myTeam > 1 && team(p.number) === myTeam)
  const enemies = a.players.filter((p) => !p.me && !allies.includes(p))
  const lately = queuedLately(ops, a.clock, names)
  const describe = (p: PlayerLine) => player(a, p, lately.get(p.number) ?? {}, names)

  const alerts: string[] = []
  if (x.live && me !== null) {
    // Under attack, as the game warned the recording player.
    const attack = a.own.attacks.filter((t) => t.t > a.clock - 45_000).at(-1)
    if (attack !== undefined) {
      const by = a.players.find((p) => p.number === attack.by)?.name ?? 'an enemy'
      alerts.push(
        `Under attack by ${by} (warned ${String(Math.round((a.clock - attack.t) / 1000))} s ago).`,
      )
    }
    // The Town Center: no villager for a while, and no age or tech on it.
    const myAge = ageComing(me, names)
    const lastVillager = a.own.notices.filter((n) => VILLAGER_NOTICE.test(n.text)).at(-1)
    if (myAge === null && a.clock > 60_000 && me.state !== null && me.state.objects < 200) {
      const since = a.clock - (lastVillager?.t ?? 0)
      if (since > IDLE) {
        alerts.push(
          `No villager created for ${String(Math.round(since / 1000))} s: is the Town Center idle?`,
        )
      }
    }
    // Resources waiting to be spent.
    const age = ageOf(me)
    if (me.state !== null && me.state.resources > BANKED[age] && myAge === null) {
      alerts.push(
        `${me.state.resources.toLocaleString('en-US')} resources banked in the ${AGE_WORD[age]}: spend them.`,
      )
    }
    for (const e of enemies) {
      const coming = ageComing(e, names)
      if (coming !== null) {
        alerts.push(
          `${e.name} clicked ${AGE_WORD[coming.age]} at ${clockText(coming.clicked)}: it lands about ${clockText(coming.arrives)}.`,
        )
      }
      if (AGES.indexOf(ageOf(e) as AgeName) > AGES.indexOf(ageOf(me) as AgeName)) {
        alerts.push(`${e.name} is in the ${AGE_WORD[ageOf(e)]}, you in the ${AGE_WORD[ageOf(me)]}.`)
      }
      // A building that changes what they can make, placed for the first time lately.
      const firsts = new Map<string, number>()
      for (const s of a.sites) {
        if (s.p === e.number && !firsts.has(s.name)) firsts.set(s.name, s.t)
      }
      for (const [name, t] of firsts) {
        if (TELLING.has(name) && t > a.clock - 120_000) {
          alerts.push(`${e.name} placed a first ${name} at ${clockText(t)}.`)
        }
      }
      const theirs = Object.values(lately.get(e.number) ?? {}).reduce((s, n) => s + n, 0)
      const mineLately = lately.get(me.number) ?? {}
      const military = (q: Record<string, number>) =>
        Object.entries(q)
          .filter(([n]) => !/villager|fishing ship|trade/i.test(n))
          .reduce((s, [, n]) => s + n, 0)
      const theirMilitary = military(lately.get(e.number) ?? {})
      const myMilitary = military(mineLately)
      if (theirs > 0 && theirMilitary >= 10 && theirMilitary > 2 * myMilitary) {
        alerts.push(
          `${e.name} queued ${String(theirMilitary)} military units in the last 3 minutes, you ${String(myMilitary)}.`,
        )
      }
    }
  }

  // What happened since the cursor: the game's events and the recording
  // player's notices, grouped where they repeat.
  const from = x.since ?? a.clock - x.window * 1000
  const who = (p?: number) => a.players.find((q) => q.number === p)?.name
  const happened: string[] = []
  for (const e of a.events) {
    if (e.t > from) happened.push(`${clockText(e.t)} ${who(e.p) ?? ''} ${e.text}`.trim())
  }
  const recent = new Map<string, { t: number; n: number }>()
  for (const n of a.own.notices) {
    if (n.t <= from || /attacked by|atacad/i.test(n.text)) continue
    const row = recent.get(n.text)
    if (row === undefined) recent.set(n.text, { t: n.t, n: 1 })
    else row.n++
  }
  for (const [text, r] of recent) {
    happened.push(`${clockText(r.t)} ${text}${r.n > 1 ? ` ×${String(r.n)}` : ''}`)
  }
  for (const c of a.chat) if (c.t > from) happened.push(`${clockText(c.t)} chat: ${c.text}`)

  const mapId =
    typeof lobby.settings.resolved_map_id === 'number' ? lobby.settings.resolved_map_id : -1
  return {
    state: a.ended ? 'game over' : x.live ? 'in game' : 'not being played',
    clock: clockText(a.clock),
    cursor: a.clock,
    map: names.map(mapId) ?? `map ${String(mapId)}`,
    ...(x.holding
      ? {
          held: "A ranked game: the opponents' commands arrive only when it ends, so their side is the game's figures alone.",
        }
      : {}),
    ...(a.ended
      ? {
          result: resultOf(
            a.players.map((p) => ({ me: p.me, resigned: p.resignedAt !== undefined })),
          ),
        }
      : {}),
    alerts,
    me: me === null ? null : { ...describe(me), made: madeBy(a) },
    allies: allies.map(describe),
    enemies: enemies.map(describe),
    happened,
    ...unnamedOf(a),
  }
}

/** What the game told the recording player it made, finished and researched. */
function madeBy(a: Analysis) {
  const strip = (t: string) => t.replace(/ (Created|Built)$/i, '')
  return {
    villagersCreated: a.own.villagersCreated,
    unitsCreated: Object.fromEntries(
      a.own.created.slice(0, 12).map((c) => [strip(c.text), c.count]),
    ),
    buildingsFinished: Object.fromEntries(
      a.own.built.slice(0, 12).map((c) => [strip(c.text), c.count]),
    ),
    researchFinished: a.own.completed.map(
      (c) => `${clockText(c.t)} ${c.text.replace(/ Research Complete$/i, '')}`,
    ),
  }
}

/** One finished game for a review: who did what, when, with the economy at set minutes. */
export function review(lobby: Lobby, a: Analysis, names: Names) {
  const marks = [5, 10, 15, 20, 25, 30, 40, 50, 60].filter((m) => m * 60_000 <= a.clock)
  return {
    map: names.map(Number(lobby.settings.resolved_map_id)) ?? null,
    length: clockText(a.clock),
    ...unnamedOf(a),
    result: resultOf(a.players.map((p) => ({ me: p.me, resigned: p.resignedAt !== undefined }))),
    players: a.players.map((p) => ({
      name: p.name,
      civ: p.civ,
      me: p.me,
      ages: ages(p, names),
      ...(p.resignedAt === undefined ? {} : { resigned: clockText(p.resignedAt) }),
      villagersQueued: p.villagersQueued,
      militaryQueued: p.militaryQueued,
      queued: Object.fromEntries(p.queued.slice(0, 12).map((q) => [q.name, q.count])),
      placed: placed(a, p.number),
      apm: p.apm,
      market: p.market,
      buildOrder: buildOrder(a, p).slice(0, 40),
      economy: Object.fromEntries(
        marks.map((m) => {
          const f = figureAgo(p, m * 60_000, 0)
          return [
            `${String(m)}:00`,
            f === undefined ? null : { objects: f.objects, resources: f.resources },
          ]
        }),
      ),
    })),
    made: madeBy(a),
    events: a.events.map((e) =>
      `${clockText(e.t)} ${a.players.find((p) => p.number === e.p)?.name ?? ''} ${e.text}`.trim(),
    ),
  }
}

/** A player's buildings and techs in the order clicked, repeats folded. */
export function buildOrder(a: Analysis, p: PlayerLine): string[] {
  const steps = [
    ...a.sites.filter((s) => s.p === p.number).map((s) => ({ t: s.t, text: s.name })),
    ...p.researched.map((r) => ({ t: r.t, text: r.name })),
  ].sort((x, y) => x.t - y.t)
  const out: { t: number; text: string; n: number }[] = []
  for (const s of steps) {
    const last = out.at(-1)
    if (last?.text === s.text) last.n++
    else out.push({ ...s, n: 1 })
  }
  return out.map((s) => `${clockText(s.t)} ${s.text}${s.n > 1 ? ` ×${String(s.n)}` : ''}`)
}

/**
 * The ids in this game no dataset names yet, as they appear above ("tech
 * 906"). Absent when there are none. The assistant asks the player what one
 * is and saves the answer with aoe.name.
 */
function unnamedOf(a: Analysis) {
  return a.unnamed.length === 0 ? {} : { unnamed: a.unnamed.map((u) => u.label) }
}
