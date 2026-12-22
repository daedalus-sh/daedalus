import { asValidator, int, obj, str, withMessage } from '../lib/contract/decode'
import { controllerOwned } from '../lib/controller-owned'
import type { NodesBinding } from '../lib/nodes-file'
import { adminFn, readFn } from './fn'

// Settings › Features (wave 6.6.6): what each machine may offer, what it
// refuses itself, and which machine serves each model alias. Only the
// controller reads and moves these (agent/src/service/web/nodes/placement.rs):
// Node answers null, and the tab stays hidden, until `placement.get` runs in
// Rust; its two writes refuse until `placement.assign` and
// `placement.withdraw` do. A feature's override and reset are not here: they
// are the machine's policy (machine.policy), as on the Machines tab.

export type FeatureDef = {
  id: string
  label: string
  /** `machine`: set per machine, over the fleet's default. `box`: a module. */
  scope: 'machine' | 'box'
  /** The policy key (`providers.lemonade.offer` is the provider's offer). */
  key: string | null
  default: boolean | null
  module: string | null
  /** A box feature: whether its module runs. */
  enabled: boolean | null
  /** The machine's allow entries the feature needs. */
  entries: string[]
}

export type MachineFeature = {
  /** What this machine's policy says; null is the fleet's default. */
  override: boolean | null
  effective: boolean
  /** The machine's own config refuses what the feature needs. */
  refused: boolean
}

export type FeatureMachine = {
  id: string
  name: string
  os: string
  connected: boolean
  lastSeen: string | null
  allow: {
    entries: string[] | null
    unknown: string[]
    policy_refused: string[]
    commands_refused: Json[]
  } | null
  features: Record<string, MachineFeature>
  /** Its policy's providers, for a patch of one of them. */
  providers: Record<string, { [k: string]: Json }>
}

/** A JSON value, as the controller sends it. */
type Json = string | number | boolean | null | Json[] | { [k: string]: Json }

export type Target = { machine: string; kind: string; model: string }

export type Offer = Target & {
  /** Model hosting is on there (the provider is offered). */
  offered: boolean
  /** The plan would offer this model under the alias. */
  offer: boolean
  downloaded: boolean
  reachable: boolean
  reportedAt: string | null
  /** The machine's own settings refuse providers. */
  refused: boolean
}

export type AliasView = {
  alias: string
  /**
   * What an assignment names: the stored binding's revision in
   * site/nodes.json, 0 when the file holds none for the alias.
   */
  revision: number
  /** The stored binding (site/nodes.json), if one; machine null once withdrawn. */
  binding: NodesBinding | null
  /** The stored binding is not the one the running generation was built with. */
  pending: boolean
  chosen: Target | null
  active: { target: Target | null; upstream: string } | null
  conflict: string | null
  offers: Offer[]
}

export type GatewaySync = {
  at: number
  created: string[]
  updated: string[]
  deleted: string[]
  kept: string[]
  skipped: { alias: string; why: string }[]
  error: string | null
}

export type Placement = {
  features: FeatureDef[]
  machines: FeatureMachine[]
  gateway: {
    module: string
    enabled: boolean
    configured: boolean
    error: string | null
    lastSync: GatewaySync | null
  }
  aliases: AliasView[]
}

export type PlacementAnswer =
  | { ok: true; already?: boolean }
  | { ok: false; reason: string; incomplete?: boolean }

export const fetchPlacement = readFn.handler(
  async (): Promise<Placement | null> => controllerOwned('placement.get'),
)

/** Serve `alias` from one machine's model: the only way an alias moves. */
export const assignPlacementFn = adminFn
  .validator(
    asValidator(
      withMessage(
        obj({ alias: str, machine: str, kind: str, model: str, revision: int }),
        'expected { alias, machine, kind, model, revision }',
      ),
    ),
  )
  .handler(async (): Promise<PlacementAnswer> => controllerOwned('placement.assign'))

/** Stop serving `alias` from every machine that offers it. */
export const withdrawPlacementFn = adminFn
  .validator(
    asValidator(withMessage(obj({ alias: str, revision: int }), 'expected { alias, revision }')),
  )
  .handler(async (): Promise<PlacementAnswer> => controllerOwned('placement.withdraw'))
