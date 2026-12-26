// Generated from agent/controller-core/src/operations/ (agent/gate.sh gen). Do not edit.
import { operation } from '../lib/operation'
import type {
  OwnHome,
} from '../lib/operation-types'

export const addHomeAppFn = operation<
  { id: string },
  OwnHome
>('home.add_app', 'W')

export const fetchOwnHomeFn = operation<
  undefined,
  OwnHome
>('home.own', 'R')

export const setHomeModelsFn = operation<
  { on: boolean },
  OwnHome
>('home.set_models', 'W')
