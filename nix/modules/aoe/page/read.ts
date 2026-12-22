import type { Analysis, GameSummary, Lobby } from './analysis'

export type Status = {
  live: boolean
  ended: boolean
  clock: number
  ops: number
  bytes: number
  holding: boolean
  lost: string | null
}

export type AoeMachine = {
  id: string
  name: string
  at: string
  found: boolean
  dirs: string[]
  looked: string[]
  recordings: number
  playing: {
    key: string
    file: string | null
  } | null
  error: string | null
  dropped: number
  screen: {
    at: string
    width: number
    height: number
  } | null
}

export type AoeGame = {
  key: string
  nodeId: string | null
  /** The lobby without the map's tiles (`map` below carries those). */
  lobby: Omit<Lobby, 'map'>
  map: Lobby['map'] & {
    palette: Record<number, string>
  }
  status: Status | null
  /** Whether frames of it are arriving now. */
  live: boolean
  analysis: Analysis
  summary: GameSummary
}

export type AoeLive = {
  machines: AoeMachine[]
  game: AoeGame | null
}

export type AoeListItem = {
  key: string
  nodeId: string | null
  startedAt: string | null
  endedAt: string | null
  ops: number
  live: boolean
  summary: Partial<GameSummary>
}

/** The kept games, newest first, and what their tables hold. */
export type AoeList = {
  games: AoeListItem[]
  storage: {
    table: string
    bytes: number
    rows: number
  }[]
}
