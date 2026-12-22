import type { AoeListItem, AoeLive } from './read'

/** What the page draws: the game now, and the kept ones. */
export type Data = {
  live: AoeLive
  games: AoeListItem[]
  storage: {
    table: string
    bytes: number
    rows: number
  }[]
}
