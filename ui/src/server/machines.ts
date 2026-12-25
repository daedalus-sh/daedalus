// Generated from agent/controller-core/src/operations/ (agent/gate.sh gen). Do not edit.
import { operation } from '../lib/operation'
import type {
  AccessorySystemData,
  BoxHead,
  Look,
  NodeRow,
  NodeSystemData,
} from '../lib/operation-types'

export const fetchNodeSystemFn = operation<
  { id: string; board?: boolean; browsers?: boolean; macos?: boolean; ios?: boolean },
  NodeSystemData | null
>('machine.report', 'R')

export const fetchAccessorySystemFn = operation<
  { id: string; releases?: boolean },
  AccessorySystemData | null
>('machines.accessory_system', 'R')

export const fetchBoxHeadFn = operation<
  undefined,
  BoxHead
>('machines.box_head', 'R')

export const fetchInventoryFn = operation<
  { id: string | null },
  Look
>('machines.inventory', 'R')

export const fetchMachineNodesFn = operation<
  undefined,
  NodeRow[]
>('machines.machine_nodes', 'R')
