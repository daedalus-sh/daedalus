// Generated from agent/controller-core/src/operations/ (agent/gate.sh gen). Do not edit.
import { operation } from '../lib/operation'
import type {
  Placement,
  PlacementAnswer,
} from '../lib/operation-types'

export const assignPlacementFn = operation<
  { alias: string; revision: number; computers: { machine: string; kind: string; model: string }[]; wake: boolean; outside: string | null },
  PlacementAnswer
>('placement.assign', 'W')

export const fetchPlacement = operation<
  undefined,
  Placement | null
>('placement.get', 'R')

export const withdrawPlacementFn = operation<
  { alias: string; revision: number },
  PlacementAnswer
>('placement.withdraw', 'W')
