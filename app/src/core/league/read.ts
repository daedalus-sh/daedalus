import type { Scoreboard } from '../../lib/league/board'
import type { GameSummary, Json, LiveSummary, PHASE_KEYS } from '../../lib/league/summary'

export type LeagueKey = {
  kind: string
  key: string
  at: string
  seq: number
  bytes: number
  absent: boolean
}

export type LeagueMachine = {
  id: string
  name: string
  client: {
    running: boolean
    phase: string | null
    tls: string | null
    install: string | null
    errors: Record<string, string>
    dropped: number
    at: string
  } | null
  /** The bodies the page draws, by name (lib/league/summary.ts PHASE_KEYS). */
  bodies: Partial<Record<keyof typeof PHASE_KEYS, Json>>
  live: LiveSummary | null
  liveAt: string | null
  /** The newest picture of the game window (screen.ts), without its bytes. */
  screen: {
    at: string
    width: number
    height: number
  } | null
  /** Champion id → name, from the client's champion list (champion select names ids only). */
  champions: Record<number, string>
  keys: LeagueKey[]
}

export type LeagueLive = {
  machines: LeagueMachine[]
  policy: {
    frameGames: number
    gamesKept: number
  }
}

/** One key's newest body, whole. */
export type LeagueBody = {
  at: string
  body: Json
}

export type GameListItem = {
  gameId: number
  startedAt: string | null
  endedAt: string | null
  summary: GameSummary
  frames: number
  has: {
    detail: boolean
    timeline: boolean
    eog: boolean
  }
}

/** The kept games, newest first, and what their tables hold. */
export type GameList = {
  games: GameListItem[]
  storage: {
    table: string
    bytes: number
    rows: number
  }[]
}

/** One point of a game's live series. */
export type GamePoint = {
  t: number
  teams: Record<
    string,
    {
      kills: number
      itemGold: number
    }
  >
  me: {
    gold: number | null
    level: number | null
    cs: number | null
  }
  players: {
    champion: string
    team: string
    level: number | null
    cs: number
    kills: number
    deaths: number
    assists: number
    itemGold: number
  }[]
}

export type GameDetail = {
  gameId: number
  summary: GameSummary
  startedAt: string | null
  endedAt: string | null
  series: GamePoint[]
  final: LiveSummary | null
  /** The final scoreboard, from the match history's record (lib/league/board.ts). */
  board: Scoreboard | null
  keys: {
    kind: string
    key: string
    count: number
    bytes: number
  }[]
  bodies: {
    champSelect: Json
    session: Json
    eog: Json
    detail: Json
    timeline: Json
    live: Json
  }
}
