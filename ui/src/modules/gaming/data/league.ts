import type { GameListItem, LeagueLive } from '../../../core/league/read'

export type LeagueData = {
  live: LeagueLive
  games: GameListItem[]
  storage: {
    table: string
    bytes: number
    rows: number
  }[]
}
