import type { GameListItem, LeagueLive } from './read'

/** What the page draws: the clients now, and the kept games. */
export type Data = {
  live: LeagueLive
  games: GameListItem[]
  storage: {
    table: string
    bytes: number
    rows: number
  }[]
}
