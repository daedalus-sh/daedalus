// Generated from agent/controller-core/src/operations/ (agent/gate.sh gen). Do not edit.
import { operation } from '../lib/operation'
import type {
  Activity,
  ActivityAsk,
  Broke,
  CopyList,
  EndingList,
  HealthAsk,
  HealthDays,
  Playing,
  RunList,
  Verdict,
  WaitingList,
} from '../lib/operation-types'

export const fetchActivity = operation<
  ActivityAsk,
  Activity
>('runs.activity', 'R')

export const fetchBroke = operation<
  undefined,
  Broke
>('runs.broke', 'R')

export const fetchCopies = operation<
  undefined,
  CopyList
>('runs.copies', 'R')

export const fetchDates = operation<
  undefined,
  EndingList
>('runs.dates', 'R')

export const fetchHealth = operation<
  HealthAsk,
  HealthDays
>('runs.health', 'R')

export const fetchRuns = operation<
  undefined,
  RunList
>('runs.list', 'R')

export const fetchPlaying = operation<
  undefined,
  Playing
>('runs.now', 'R')

export const fetchVerdict = operation<
  undefined,
  Verdict
>('runs.verdict', 'R')

export const fetchWaiting = operation<
  undefined,
  WaitingList
>('runs.waiting', 'R')
