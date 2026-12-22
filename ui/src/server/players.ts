// Generated from agent/controller-core/src/operations/ (agent/gate.sh gen). Do not edit.
import { operation } from '../lib/operation'
import type {
  PlayerOutcome,
} from '../lib/operation-types'

export const addPlayerFn = operation<
  { name: string; id: string; op?: boolean },
  PlayerOutcome
>('players.add_player', 'W')

export const removePlayerFn = operation<
  { uuid: string; id: string },
  PlayerOutcome
>('players.remove_player', 'W')

export const setPlayerOpFn = operation<
  { uuid: string; op: boolean; id: string },
  PlayerOutcome
>('players.set_player_op', 'W')
