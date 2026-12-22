// Generated from agent/controller-core/src/operations/ (agent/gate.sh gen). Do not edit.
import { operation } from '../lib/operation'
import type {
  NetworkDraft,
  NetworkEdit,
  NetworkEffective,
} from '../lib/operation-types'

export const fetchNetworkDraft = operation<
  undefined,
  NetworkDraft
>('network.draft', 'R')

export const fetchNetworkEffective = operation<
  undefined,
  NetworkEffective | null
>('network.effective', 'R')

export const saveNetworkEditFn = operation<
  NetworkEdit,
  NetworkDraft
>('network.save_network_edit', 'W')
