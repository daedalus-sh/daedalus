// Generated from agent/controller-core/src/operations/ (agent/gate.sh gen). Do not edit.
import { operation } from '../lib/operation'
import type {
  TabStatus,
} from '../lib/operation-types'

export const fetchTabStatus = operation<
  { module: string },
  TabStatus
>('tab_status.tab_status', 'R')
