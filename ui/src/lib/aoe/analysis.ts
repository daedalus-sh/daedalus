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

export type AgeName = 'feudal' | 'castle' | 'imperial'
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
