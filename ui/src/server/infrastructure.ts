// Generated from agent/controller-core/src/operations/ (agent/gate.sh gen). Do not edit.
import { operation } from '../lib/operation'
import type {
  Accounts,
  Roles,
} from '../lib/operation-types'

export const fetchAccounts = operation<
  undefined,
  Accounts | null
>('accounts.list', 'R')

export const fetchRoles = operation<
  undefined,
  Roles | null
>('roles.list', 'R')
