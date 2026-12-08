// What an Age of Empires II recording says, added up: per player their ages,
// what they queued, placed and researched, the market, their pace and the
// state the game's own checksum carries; for the recording player also what
// the game told them (units created, buildings finished, attacks). Pure:
// the operations are the agent's (agent/src/node/aoe/rec.rs), the names a
// `Names` the caller fetched (core/aoe/catalogue.ts).
//
// A recording holds commands, not outcomes. `queued` and `placed` count
// clicks: a unit queued may have been cancelled, a building placed may
// never have stood. The only outcomes are `state` (the stockpile's total and
// the object count, every few seconds) and the game's notices to the
// recording player (`own`). Every field says which it is.

/** Any JSON value: what a lobby's settings hold. */
export type Json = string | number | boolean | null | Json[] | { [k: string]: Json }

export type Op = { i: number; t: number; k: string; p?: number } & Record<string, unknown>

export type LobbyPlayer = {
  player_number: number
  name: string
  civ_id: number
  color_id: number
  player_type: number
  profile_id?: number
  resolved_team_id?: number
}

export type Lobby = {
  gameId: string
  owner: number
  startedAt: number
  version: string
  build: number
  file?: string | null
  players: LobbyPlayer[]
  settings: Record<string, Json>
  map: { width: number; height: number; terrain?: string; elevation?: string }
}

/** Ids to names and costs; every lookup may miss. */
export type Names = {
  unit: (id: number) => string | undefined
  building: (id: number) => string | undefined
  tech: (id: number) => string | undefined
  civ: (id: number) => string | undefined
  map: (id: number) => string | undefined
  /** A terrain's colour on the minimap, as the game draws it. */
  terrain: (id: number) => string | undefined
  /** What a unit, building or tech costs in total, and how long it takes. */
  cost: (
    kind: 'unit' | 'building' | 'tech',
    id: number,
  ) => { food: number; wood: number; gold: number; stone: number; seconds: number } | undefined
}

export const NO_NAMES: Names = {
  unit: () => undefined,
  building: () => undefined,
  tech: () => undefined,
  civ: () => undefined,
  map: () => undefined,
  terrain: () => undefined,
  cost: () => undefined,
}

/** The techs that are the three ages, by id. */
const AGES: Record<number, AgeName> = { 101: 'feudal', 102: 'castle', 103: 'imperial' }
export type AgeName = 'feudal' | 'castle' | 'imperial'
const AGE_WORDS: [RegExp, AgeName][] = [
  [/feudal/i, 'feudal'],
  [/castle|castillos/i, 'castle'],
  [/imperial/i, 'imperial'],
]
/** Both villagers (the game has two models) and the fishing ship. */
const VILLAGERS = new Set([83, 293])
const ECONOMY = new Set([83, 293, 13, 128, 204])
/** Commands that are a player doing something, for the pace. */
const NOT_ACTIONS = new Set(['chat', 'view', 'state', 'end', 'game'])

export type Tally = { id: number; name: string; count: number; first: number; last: number }
export type AgeMark = { clicked?: number; reached?: number }
export type StatePoint = { t: number; resources: number; objects: number }

export type PlayerLine = {
  number: number
  name: string
  civ: string
  civId: number
  color: number
  human: boolean
  me: boolean
  /** When each age was clicked (a command) and reached (the game's notice). */
  ages: Partial<Record<AgeName, AgeMark>>
  /** Units queued, by clicks: not what was made. */
  queued: Tally[]
  villagersQueued: number
  militaryQueued: number
  /** Buildings placed, by spot: not what was finished. */
  placed: Tally[]
  /** Techs clicked, in order (the ages among them). */
  researched: { id: number; name: string; t: number }[]
  market: { bought: Record<string, number>; sold: Record<string, number> }
  tributed: { to: number; food: number; wood: number; gold: number; stone: number }[]
  /** Commands given, and per minute of game. */
  actions: number
  apm: number
  /** The checksum's values: the stockpile's total and the object count. */
  state: StatePoint | null
  series: StatePoint[]
  resignedAt?: number
}

export type Own = {
  /** Units the game said were created, by its own wording. */
  created: { text: string; count: number }[]
  built: { text: string; count: number }[]
  completed: { text: string; t: number }[]
  /** Every other notice, counted. */
  other: { text: string; count: number }[]
  /** Every notice, in order, with its moment. */
  notices: { t: number; text: string }[]
  villagersCreated: number
  /** When the game warned of an attack, and by which player. */
  attacks: { t: number; by: number | null }[]
}

/** A building placed: where and when (a click, not a finished building). */
export type Site = { p: number; id: number; name: string; x: number; y: number; t: number }

export type GameEvent = { t: number; p?: number; kind: string; text: string }

export type Analysis = {
  clock: number
  ended: boolean
  players: PlayerLine[]
  own: Own
  sites: Site[]
  /** What happened worth a line, oldest first. */
  events: GameEvent[]
  chat: { t: number; text: string }[]
  /** Final ratings, when the recording carried them. */
  ratings: { p: number; rating: number; rank: number }[]
  /** The ids no dataset and no one has named yet, shown as "tech 906". */
  unnamed: Unnamed[]
}

/** The kinds of id a name can be taught for (core/aoe/catalogue.ts `teach`). */
export const NAME_KINDS = ['unit', 'building', 'tech', 'civ', 'map'] as const
export type NameKind = (typeof NAME_KINDS)[number]
export type Unnamed = { kind: NameKind; id: number; label: string }

const RESOURCES = ['food', 'wood', 'stone', 'gold']

function num(v: unknown): number | undefined {
  return typeof v === 'number' && Number.isFinite(v) ? v : undefined
}

function tally(map: Map<number, Tally>, id: number, name: string, t: number, n: number): void {
  const row = map.get(id)
  if (row === undefined) map.set(id, { id, name, count: n, first: t, last: t })
  else {
    row.count += n
    row.last = t
  }
}

/** `--Villager Created--` and the like: the text between the dashes. */
function noticeOf(text: string): string | null {
  const m = /^(?:<[A-Z]+>)?--(.+)--$/.exec(text.trim())
  return m === null ? null : (m[1] ?? '').trim()
}

function count(map: Map<string, number>, text: string): void {
  map.set(text, (map.get(text) ?? 0) + 1)
}

const sorted = (m: Map<string, number>) =>
  [...m.entries()].map(([text, n]) => ({ text, count: n })).sort((a, b) => b.count - a.count)

/** Everything `ops` says about the game `lobby` set up. */
export function analyse(lobby: Lobby, ops: Op[], names: Names = NO_NAMES): Analysis {
  // Every lookup goes through here, so the ids nothing names are known.
  const unnamed = new Map<string, Unnamed>()
  const named = (kind: NameKind, id: number): string => {
    const name = names[kind](id)
    if (name !== undefined) return name
    const label = `${kind} ${String(id)}`
    unnamed.set(label, { kind, id, label })
    return label
  }
  named('map', num(lobby.settings.resolved_map_id) ?? -1)
  const lines = new Map<number, PlayerLine>()
  const queued = new Map<number, Map<number, Tally>>()
  const placed = new Map<number, Map<number, Tally>>()
  const spots = new Map<number, Set<string>>()
  for (const p of lobby.players) {
    lines.set(p.player_number, {
      number: p.player_number,
      name: p.name,
      civ: named('civ', p.civ_id),
      civId: p.civ_id,
      color: p.color_id,
      human: p.player_type === 2,
      me: p.player_number === lobby.owner,
      ages: {},
      queued: [],
      villagersQueued: 0,
      militaryQueued: 0,
      placed: [],
      researched: [],
      market: { bought: {}, sold: {} },
      tributed: [],
      actions: 0,
      apm: 0,
      state: null,
      series: [],
    })
    queued.set(p.player_number, new Map())
    placed.set(p.player_number, new Map())
    spots.set(p.player_number, new Set())
  }

  const events: GameEvent[] = []
  const sites: Site[] = []
  const chat: { t: number; text: string }[] = []
  const created = new Map<string, number>()
  const built = new Map<string, number>()
  const other = new Map<string, number>()
  const own: Own = {
    created: [],
    built: [],
    completed: [],
    other: [],
    villagersCreated: 0,
    attacks: [],
    notices: [],
  }
  let clock = 0
  let ended = false
  let ratings: Analysis['ratings'] = []

  for (const op of ops) {
    if (op.t > clock) clock = op.t
    const line = op.p === undefined ? undefined : lines.get(op.p)
    if (line !== undefined && !NOT_ACTIONS.has(op.k)) line.actions++
    switch (op.k) {
      case 'queue': {
        const id = num(op.unit)
        const n = num(op.amount) ?? 1
        if (line === undefined || id === undefined) break
        const mine = queued.get(line.number)
        if (mine !== undefined) tally(mine, id, named('unit', id), op.t, n)
        if (VILLAGERS.has(id)) line.villagersQueued += n
        else if (!ECONOMY.has(id)) line.militaryQueued += n
        break
      }
      case 'build':
      case 'wall': {
        const id = num(op.building)
        if (line === undefined || id === undefined) break
        // The same spot clicked again (more builders sent) is one building.
        const spot = `${String(id)} ${String(op.x)} ${String(op.y)}`
        const seen = spots.get(line.number)
        if (seen === undefined || seen.has(spot)) break
        seen.add(spot)
        const mine = placed.get(line.number)
        const name = named('building', id)
        sites.push({ p: line.number, id, name, x: num(op.x) ?? 0, y: num(op.y) ?? 0, t: op.t })
        if (mine !== undefined) tally(mine, id, name, op.t, 1)
        break
      }
      case 'research': {
        const id = num(op.tech)
        if (line === undefined || id === undefined) break
        const name = named('tech', id)
        // The same tech clicked again within seconds (a double click, or a
        // second building) is one research: only one can run.
        const again = line.researched.filter((r) => r.id === id).at(-1)
        if (again !== undefined && op.t - again.t < 10_000) break
        line.researched.push({ id, name, t: op.t })
        const age = AGES[id]
        if (age !== undefined) {
          line.ages[age] = { ...line.ages[age], clicked: op.t }
          events.push({ t: op.t, p: line.number, kind: 'age-click', text: `clicks ${name}` })
        }
        break
      }
      case 'buy':
      case 'sell': {
        const res = RESOURCES[num(op.resource) ?? -1] ?? `resource ${String(op.resource)}`
        if (line === undefined) break
        const book = op.k === 'buy' ? line.market.bought : line.market.sold
        book[res] = (book[res] ?? 0) + (num(op.amount) ?? 0)
        break
      }
      case 'tribute': {
        if (line === undefined) break
        line.tributed.push({
          to: num(op.to) ?? 0,
          food: num(op.food) ?? 0,
          wood: num(op.wood) ?? 0,
          gold: num(op.gold) ?? 0,
          stone: num(op.stone) ?? 0,
        })
        break
      }
      case 'resign': {
        if (line === undefined) break
        line.resignedAt = op.t
        events.push({ t: op.t, p: line.number, kind: 'resign', text: 'resigns' })
        break
      }
      case 'state': {
        const players = Array.isArray(op.players) ? op.players : []
        for (const raw of players) {
          const s = raw as Record<string, unknown>
          const target = lines.get(num(s.p) ?? -1)
          if (target === undefined) continue
          const point = { t: op.t, resources: num(s.resources) ?? 0, objects: num(s.objects) ?? 0 }
          target.state = point
          target.series.push(point)
        }
        break
      }
      case 'chat': {
        const text = typeof op.text === 'string' ? op.text : ''
        const notice = noticeOf(text)
        if (notice === null) {
          const advanced = /<player_id,(\d+),\d+>\s*(.*)$/.exec(text)
          const age = AGE_WORDS.find(([re]) => re.test(advanced?.[2] ?? ''))?.[1]
          const who = lines.get(Number(advanced?.[1] ?? -1))
          if (advanced !== null && age !== undefined && who !== undefined) {
            who.ages[age] = { ...who.ages[age], reached: op.t }
            events.push({
              t: op.t,
              p: who.number,
              kind: 'age',
              text: `reaches the ${age.charAt(0).toUpperCase()}${age.slice(1)} Age`,
            })
          } else {
            // The game names players by a tag; a line of chat reads better with the name.
            const said = text
              .replace(/^@#\d+/, '')
              .replace(
                /<player_id,(\d+),\d+>/g,
                (_, n: string) => lines.get(Number(n))?.name ?? `player ${n}`,
              )
            chat.push({ t: op.t, text: said })
          }
          break
        }
        own.notices.push({ t: op.t, text: notice })
        const attack = /attacked by Player (\d+)|atacad\w* por (?:el )?jugador (\d+)/i.exec(notice)
        if (attack !== null) {
          own.attacks.push({ t: op.t, by: Number(attack[1] ?? attack[2]) })
        } else if (/ Created$| cread[oa]s?$/i.test(notice)) {
          count(created, notice)
          if (/villager|aldean/i.test(notice)) own.villagersCreated++
        } else if (/ Built$| construid[oa]s?$/i.test(notice)) {
          count(built, notice)
        } else if (/Research Complete$|investigaci[oó]n/i.test(notice)) {
          own.completed.push({ text: notice, t: op.t })
        } else {
          count(other, notice)
        }
        break
      }
      case 'end': {
        ended = true
        const boards = Array.isArray(op.leaderboards) ? op.leaderboards : []
        const board = boards[0] as { players?: unknown } | undefined
        ratings = (Array.isArray(board?.players) ? board.players : []).map((r) => {
          const row = r as Record<string, unknown>
          return { p: num(row.p) ?? 0, rating: num(row.rating) ?? 0, rank: num(row.rank) ?? 0 }
        })
        break
      }
      default:
        break
    }
  }

  const minutes = Math.max(clock / 60_000, 1 / 60)
  for (const line of lines.values()) {
    line.queued = [...(queued.get(line.number)?.values() ?? [])].sort((a, b) => b.count - a.count)
    line.placed = [...(placed.get(line.number)?.values() ?? [])].sort((a, b) => a.first - b.first)
    line.apm = Math.round(line.actions / minutes)
  }
  own.created = sorted(created)
  own.built = sorted(built)
  own.other = sorted(other)
  // An attack warning repeats while the fight goes on: one per half minute.
  own.attacks = own.attacks.filter((a, n, all) => n === 0 || a.t - (all[n - 1]?.t ?? 0) > 30_000)
  for (const a of own.attacks) {
    events.push({
      t: a.t,
      p: a.by ?? undefined,
      kind: 'attack',
      text: 'attacks the recording player',
    })
  }
  events.sort((a, b) => a.t - b.t)
  return {
    clock,
    ended,
    players: [...lines.values()],
    own,
    sites,
    events,
    chat,
    ratings,
    unnamed: [...unnamed.values()],
  }
}

/** `mm:ss` of a game clock in milliseconds. */
export function clockText(ms: number): string {
  const s = Math.floor(ms / 1000)
  return `${String(Math.floor(s / 60))}:${String(s % 60).padStart(2, '0')}`
}

/** What the games list shows of one game. */
export type GameSummary = {
  map: string
  mapId: number
  duration: number
  ended: boolean
  ranked: boolean
  players: {
    number: number
    name: string
    civ: string
    civId: number
    me: boolean
    resigned: boolean
    ages: Partial<Record<AgeName, number>>
  }[]
}

export function summarise(lobby: Lobby, a: Analysis, names: Names = NO_NAMES): GameSummary {
  const mapId = num(lobby.settings.resolved_map_id) ?? -1
  return {
    map: names.map(mapId) ?? `map ${String(mapId)}`,
    mapId,
    duration: a.clock,
    ended: a.ended,
    ranked: lobby.settings.ranked === true || lobby.settings.matchmaking === true,
    players: a.players.map((p) => ({
      number: p.number,
      name: p.name,
      civ: p.civ,
      civId: p.civId,
      me: p.me,
      resigned: p.resignedAt !== undefined,
      ages: Object.fromEntries(
        Object.entries(p.ages).map(([age, mark]) => [age, mark.reached ?? mark.clicked ?? 0]),
      ),
    })),
  }
}
