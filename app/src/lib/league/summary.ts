// What the League pages and the game list read out of the bodies the agent
// pushes — every shape here is Riot's, undocumented and unversioned, so each
// read is defensive and a field that is not there is null, never a throw.
// Pure: the ingest (core/league/) and the views both call it.

/** A JSON value, as Riot sends it: what a server fn may hand the page. */
export type Json = string | number | boolean | null | Json[] | { [k: string]: Json }
export const PHASE_KEYS = {
  gameflow: '/lol-gameflow/v1/session',
  champSelect: '/lol-champ-select/v1/session',
  eog: '/lol-end-of-game/v1/eog-stats-block',
  summoner: '/lol-summoner/v1/current-summoner',
  ranked: '/lol-ranked/v1/current-ranked-stats',
  lobby: '/lol-lobby/v2/lobby',
  search: '/lol-matchmaking/v1/search',
  history: '/lol-match-history/v1/products/lol/current-summoner/matches?begIndex=0&endIndex=19',
  builds: '/system/v1/builds',
  honor: '/lol-honor-v2/v1/profile',
  masteryScore: '/lol-champion-mastery/v1/local-player/champion-mastery-score',
  region: '/riotclient/region-locale',
  challenges: '/lol-challenges/v1/summary-player-data/local-player',
} as const

export type LivePlayer = {
  riotId: string
  champion: string
  team: string
  position: string | null
  level: number | null
  kills: number
  deaths: number
  assists: number
  cs: number
  wardScore: number
  isDead: boolean
  respawn: number | null
  items: { id: number; name: string; count: number; price: number; slot: number }[]
  itemGold: number
  spells: string[]
  keystone: string | null
  isBot: boolean
}

export type LiveTeam = { kills: number; itemGold: number; players: LivePlayer[] }

export type LiveEvent = { id: number; name: string; time: number; detail: Record<string, Json> }

export type LiveSummary = {
  gameTime: number
  mode: string | null
  map: string | null
  me: {
    riotId: string | null
    gold: number | null
    level: number | null
    stats: Record<string, Json>
    team: string | null
  }
  teams: Record<string, LiveTeam>
  events: LiveEvent[]
}

/** What the game list shows of one game. */
export type GameSummary = {
  champion: string | null
  championId: number | null
  mode: string | null
  queue: string | null
  result: 'win' | 'loss' | null
  kills: number | null
  deaths: number | null
  assists: number | null
  cs: number | null
  gold: number | null
  durationSecs: number | null
  startedAt: string | null
}

/** Riot's queue ids for the queues people play; another id is named by its number. */
const QUEUES: Record<number, string> = {
  400: 'Normal Draft',
  420: 'Ranked Solo/Duo',
  430: 'Normal Blind',
  440: 'Ranked Flex',
  450: 'ARAM',
  480: 'Swiftplay',
  490: 'Quickplay',
  700: 'Clash',
  830: 'Co-op vs AI (Intro)',
  840: 'Co-op vs AI (Beginner)',
  850: 'Co-op vs AI (Intermediate)',
  900: 'ARURF',
  1700: 'Arena',
  1900: 'URF',
}

export function queueName(id: number | null): string | null {
  if (id === null || id <= 0) return null
  return QUEUES[id] ?? `Queue ${String(id)}`
}
