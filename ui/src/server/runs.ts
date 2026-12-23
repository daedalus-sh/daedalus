// Generated from agent/controller-core/src/operations/ (agent/gate.sh gen). Do not edit.
import { operation } from '../lib/operation'
import type {
  CopyList,
  RunList,
} from '../lib/operation-types'

export const fetchCopies = operation<
  undefined,
  CopyList
>('runs.copies', 'R')

export const fetchRuns = operation<
  undefined,
  RunList
>('runs.list', 'R')
