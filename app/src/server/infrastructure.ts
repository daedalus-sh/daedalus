import { controllerOwned } from '../lib/controller-owned'
import { readFn } from './fn'

// Settings › Infrastructure and Settings › Accounts (wave 6.6.4).
//
// Roles, their providers and dependents, and the accounts the box holds
// credentials for, come from the modules' manifests, which only the
// controller reads (agent/src/service/web/infrastructure.rs). Node answers
// null, and the two tabs stay hidden, until `roles.list` and
// `accounts.list` run on the controller. A switch is not here: it is the
// module switch that already exists (modules.set_module_enabled), into the
// draft, landed by Apply.

/** One need on a role or a module: who has it, and what it does without it. */
export type Need = {
  module: string
  need: string
  enabled: boolean
  /** `block`: it cannot stay on without it. `degrade`: it keeps running and loses what `reason` says. */
  missing: string
  reason: string
  /** The role the need names, when it names a role rather than a module. */
  via?: string
}

export type Role = {
  /** Every module that can fill it, on or off. */
  candidates: string[]
  provider: string | null
  /** A dependent that is on blocks without it: the role has no switch. */
  required: boolean
  consumers: Need[]
}

export type Provider = {
  name: string
  enabled: boolean
  provides: string[]
  required: boolean
  dependents: Need[]
  /** What stops with it, predicted from its manifest's provenance: never what an Apply restarted. */
  impact: { runs: string[]; units: string[] }
}

export type Roles = { roles: Record<string, Role>; modules: Record<string, Provider> }

export type Account = {
  label: string
  /** The Settings tab where its credential is replaced. */
  settings: string | null
  /** The modules and stacks that use it. Never its value. */
  users: string[]
}

export type Accounts = { accounts: Record<string, Account> }

export const fetchRoles = readFn.handler(
  async (): Promise<Roles | null> => controllerOwned('roles.list'),
)

export const fetchAccounts = readFn.handler(
  async (): Promise<Accounts | null> => controllerOwned('accounts.list'),
)
