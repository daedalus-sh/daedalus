/**
 * Devices › What each does (wave 6.6.6): a feature's override as a machine
 * policy patch, and what an alias row says.
 *
 * An override is the machine's own policy key, written as the Machines tab
 * writes it (machine.policy); a reset unsets it, so the fleet's default
 * applies again. Model hosting's key is its provider's `offer`, inside the
 * machine's `providers`. Santree is turned on only through its
 * confirmation, never a patch. Local refusal wins: a machine whose own
 * settings refuse a feature is shown so, whatever the box asks.
 *
 * An alias moves only when the operator assigns it (decision D20): the row
 * says who the plan chooses, what the gateway routes to now, the offers and
 * their last reports, and when an Apply is what is missing.
 */

import type { ModuleSwitch } from '../module-switch'
import type {
  AliasView,
  FeatureDef,
  FeatureMachine,
  NodePolicy,
  Placement,
  Target,
} from '../operation-types'

export type PolicyPatch = { id: string; set: Record<string, unknown>; unset: (keyof NodePolicy)[] }

/** The provider key of model hosting. */
const HOSTING = 'providers.lemonade.offer'
/** Before the id, in an integration's key. */
const INTEGRATION = 'integrations.'

/**
 * The patch that sets `feature` on `machine` to `value`, or resets it
 * (null). `confirm` when the feature turns on only through its own
 * confirmation (Santree).
 */
export function featurePatch(
  feature: FeatureDef,
  machine: FeatureMachine,
  value: boolean | null,
): PolicyPatch | 'confirm' | null {
  if (feature.key === null) return null
  if (feature.key === 'santree' && value === true) return 'confirm'
  if (feature.key === HOSTING) {
    const providers: Record<string, Record<string, unknown>> = structuredClone(machine.providers)
    const lemonade = { ...(providers.lemonade ?? {}) }
    if (value === null) delete lemonade.offer
    else lemonade.offer = value
    providers.lemonade = lemonade
    return { id: machine.id, set: { providers }, unset: [] }
  }
  if (feature.key.startsWith(INTEGRATION)) {
    const { [feature.id]: _was, ...rest } = machine.integrations
    const integrations = value === null ? rest : { ...rest, [feature.id]: value }
    return Object.keys(integrations).length === 0
      ? { id: machine.id, set: {}, unset: ['integrations'] }
      : { id: machine.id, set: { integrations }, unset: [] }
  }
  return value === null
    ? { id: machine.id, set: {}, unset: [feature.key as keyof NodePolicy] }
    : { id: machine.id, set: { [feature.key]: value }, unset: [] }
}

/** Where Santree's confirmation is: the Machines tab, for this machine. */
export function santreeConfirm(machineId: string): {
  tab: 'machines'
  node: string
  santree: 'on'
} {
  return { tab: 'machines', node: machineId, santree: 'on' }
}

export function sameTarget(a: Target | null | undefined, b: Target | null | undefined): boolean {
  return (
    a != null && b != null && a.machine === b.machine && a.kind === b.kind && a.model === b.model
  )
}

export type AliasState =
  | 'serving'
  | 'moving'
  | 'unavailable'
  | 'conflict'
  | 'unassigned'
  | 'pending-apply'
  | 'no-gateway'

/**
 * What an alias row says first:
 * - `pending-apply`: the gateway's module is on in the draft, not yet built;
 * - `no-gateway`: the gateway does not run and is not on its way;
 * - `serving`: the gateway routes it to the offer the plan chooses;
 * - `moving`: chosen, not yet routed there (the sync runs straight after a change);
 * - `unavailable`: the gateway still routes it to an offer that no longer
 *   answers; the assignment is kept and nothing moves to another machine;
 * - `conflict`: two offers, or a name taken: the operator picks;
 * - `unassigned`: offered nowhere.
 */
export function aliasState(
  view: AliasView,
  gateway: Placement['gateway'],
  switches: ModuleSwitch[],
): AliasState {
  if (!gateway.enabled) {
    const sw = switches.find((s) => s.id === gateway.module)
    return sw?.desired === true ? 'pending-apply' : 'no-gateway'
  }
  if (view.chosen !== null) {
    return sameTarget(view.chosen, view.active?.target) ? 'serving' : 'moving'
  }
  if (view.active !== null) return 'unavailable'
  if (view.conflict !== null) return 'conflict'
  return 'unassigned'
}

/** The offer an alias is or was last served from, for its last report. */
export function servingOffer(view: AliasView) {
  const t = view.chosen ?? view.active?.target ?? null
  return t === null ? null : (view.offers.find((o) => sameTarget(o, t)) ?? null)
}

/** The offers the operator may assign the alias to: reported, hosted, not refused. */
export function assignable(view: AliasView) {
  return view.offers.filter(
    (o) => o.downloaded && o.offered && !o.refused && !sameTarget(o, view.chosen),
  )
}

/** Why an offer cannot take the alias, if it cannot. */
export function whyNot(o: AliasView['offers'][number]): string | null {
  if (o.refused) return 'refused by the machine'
  if (!o.offered) return 'model hosting is off there'
  if (!o.downloaded) return 'not downloaded'
  return null
}
