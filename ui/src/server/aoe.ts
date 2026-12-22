// Generated from agent/controller-core/src/operations/ (agent/gate.sh gen). Do not edit.
import { operation } from '../lib/operation'
import type {
  AoeGame,
  AoeList,
  AoeLive,
} from '../lib/operation-types'

export const fetchAoeGamesFn = operation<
  undefined,
  AoeList
>('aoe.history', 'R')

export const fetchAoeGameFn = operation<
  { key: string },
  AoeGame | null
>('aoe.match', 'R')

export const teachAoeNameFn = operation<
  { kind: 'unit' | 'building' | 'tech' | 'civ' | 'map'; id: number; name: string },
  { ok: true }
>('aoe.name', 'W')

export const fetchAoeLiveFn = operation<
  undefined,
  AoeLive
>('aoe.now', 'R')
