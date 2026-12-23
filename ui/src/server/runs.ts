// Generated from agent/controller-core/src/operations/ (agent/gate.sh gen). Do not edit.
import { operation } from '../lib/operation'
import type {
  RunList,
} from '../lib/operation-types'

export const fetchRuns = operation<
  undefined,
  RunList
>('runs.list', 'R')
