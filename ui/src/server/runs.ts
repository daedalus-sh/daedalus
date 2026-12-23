// Generated from agent/controller-core/src/operations/ (agent/gate.sh gen). Do not edit.
import { operation } from '../lib/operation'
import type {
  Activity,
  ActivityAsk,
  CopyList,
  RunList,
} from '../lib/operation-types'

export const fetchActivity = operation<
  ActivityAsk,
  Activity
>('runs.activity', 'R')

export const fetchCopies = operation<
  undefined,
  CopyList
>('runs.copies', 'R')

export const fetchRuns = operation<
  undefined,
  RunList
>('runs.list', 'R')
