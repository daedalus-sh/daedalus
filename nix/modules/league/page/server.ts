// Generated from agent/controller-core/src/operations/ (agent/gate.sh gen). Do not edit.
import { operation } from '@daedalus/ui/lib/operation'
import type {
  GameDetail,
  GameList,
  LeagueBody,
  LeagueLive,
} from './read'

export const fetchLeagueGamesFn = operation<
  undefined,
  GameList
>('league.history', 'R')

export const fetchLeagueKeyFn = operation<
  { node: string; kind: 'client' | 'lcu' | 'live'; key: string },
  LeagueBody | null
>('league.league_key', 'R')

export const fetchLeagueGameFn = operation<
  { gameId: number },
  GameDetail | null
>('league.match', 'R')

export const fetchLeagueLiveFn = operation<
  undefined,
  LeagueLive
>('league.now', 'R')
