import type { AoeListItem, AoeLive } from '../../../core/aoe/read'

export type AoeData = {
  live: AoeLive
  games: AoeListItem[]
  storage: {
    table: string
    bytes: number
    rows: number
  }[]
}
