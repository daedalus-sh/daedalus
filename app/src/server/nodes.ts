import type { CommandOk } from '../host/controller/generated'
import { servedByController } from '../host/controller-served'
import { accessoryNamePatch } from '../lib/agent/accessory'
import { NODE_COMMANDS, ROTATION_GRACES } from '../lib/agent/policy'
import { nodePolicyPatch } from '../lib/agent/policy-patch'
import { asValidator, is, literal, obj, str, withMessage } from '../lib/contract/decode'
import { nodeIdField } from '../lib/contract/fields'
import { controllerOwned } from '../lib/controller-owned'
import type { ProviderModel } from '../lib/providers/kinds'
import { isProviderKind } from '../lib/providers/kinds'
import type { BoxProviderPolicy, ResolvedModel } from '../lib/providers/policy'
import { modelPolicies } from '../lib/providers/policy'
import type { Result } from '../lib/result'
import { adminFn, readFn } from './fn'

// Server functions behind Settings › Machines. Since wave 6.3.6 the
// controller serves every one of them but "Add a phone or tablet", which is
// 6.4's (./controller-served.ts says what is left of the others): the
// decisions about a machine, its policy, the one-shot commands, the session
// host and the gateway's provider models and sync.

const nodeId = asValidator(withMessage(obj({ id: nodeIdField }), 'expected a node id'))

export const approveNodeFn = adminFn
  .validator(nodeId)
  .handler(async (): Promise<{ ok: boolean }> => servedByController('nodes.approve_node'))

export const revokeNodeFn = adminFn
  .validator(nodeId)
  .handler(async (): Promise<{ ok: boolean }> => servedByController('nodes.revoke_node'))

export const forgetNodeFn = adminFn
  .validator(nodeId)
  .handler(async (): Promise<{ ok: boolean }> => servedByController('nodes.forget_node'))

/**
 * One instruction to one machine: `claude_update` interrupts nothing;
 * `claude_restart` ends every session on the machine — the page names which.
 */
export const sendNodeCommandFn = adminFn
  .validator(
    asValidator(
      withMessage(
        obj({ id: nodeIdField, command: literal(...NODE_COMMANDS) }),
        'expected a node id and a command',
      ),
    ),
  )
  .handler(async (): Promise<CommandOk> => servedByController('machine.command'))

/** Rotate the controller's key: both served for the grace, the old one retired after it. */
export const rotateControllerKeyFn = adminFn
  .validator(
    asValidator(
      withMessage(obj({ grace: literal(...ROTATION_GRACES) }), 'expected a grace period'),
    ),
  )
  .handler(
    async (): Promise<{ fingerprint: string; retiresAt: string | null }> =>
      servedByController('nodes.rotate_controller_key'),
  )

/** Settings › Machines' cards: every decided machine with its policy, and the keys waiting. */
export const fetchMachinesFn = readFn.handler(
  async (): Promise<Awaited<ReturnType<typeof import('../lib/dashboard/machines').loadMachines>>> =>
    servedByController('machine.list'),
)

/**
 * "Add a phone or tablet" (host/pair.ts `addPhone`): a confined tunnel, a
 * single-use ticket, and the pair link as a QR code. The one answer here that
 * holds a secret — shown once, kept nowhere.
 */
export const addPhoneFn = adminFn.handler(async ({ context }) => {
  const { addPhone } = await import('../host/pair')
  const { pairDeps } = await import('../host/pair-deps')
  const deps = await pairDeps()
  if (deps === null) return { ok: false as const, reason: 'This box cannot make tunnels yet.' }
  const offer = await addPhone(deps, { actor: context.actor })
  // The link stays on the server: the QR code is all the page draws.
  return offer.ok
    ? { ok: true as const, value: { svg: offer.value.svg, expiresAt: offer.value.expiresAt } }
    : offer
})

/** A change to a policy, recorded under who made it (the card's "Last changed by"). */
export const saveNodePolicyFn = adminFn
  .validator(nodePolicyPatch)
  .handler(async (): Promise<{ ok: boolean }> => servedByController('machine.policy'))

/** Name a phone's watch: the one thing about it the box holds. */
export const saveAccessoryNameFn = adminFn
  .validator(accessoryNamePatch)
  .handler(async (): Promise<Result<true>> => servedByController('nodes.save_accessory_name'))

/** How a santree grant ended. */
export type SantreeGrant = { ok: true; already: boolean } | { ok: false; reason: string }

/**
 * Turn santree on for a machine: a shell on the box as its operator, who
 * has root through sudo, once an admin confirmed it on a page that showed
 * the machine and its key.
 */
export const grantSantreeFn = adminFn
  .validator(
    asValidator(
      withMessage(obj({ id: nodeIdField, fingerprint: str }), 'expected a node id and its key'),
    ),
  )
  .handler(async (): Promise<SantreeGrant> => servedByController('nodes.grant_santree'))

/**
 * What an Apply would do about the machines: the fields the bar shows
 * ("gaming-pc offers lemonade"), or none when site/nodes.json already
 * holds what the table would render.
 */
export const fetchNodesChangeFn = readFn.handler(
  async (): Promise<string[]> => controllerOwned('nodes.nodes_change'),
)

/* ── the session host ─────────────────────────────────────────────────── */

/** The session host's line, afresh: what the restart's confirm counts. Null on a box without one. */
export const fetchSessionHostFn = readFn.handler(
  async (): Promise<Awaited<ReturnType<typeof import('../host/session-host').readSessionHost>>> =>
    servedByController('nodes.session_host'),
)

/** Restart the session host: every live terminal ends; the page names how many first. */
export const restartSessionHostFn = adminFn.handler(
  async (): Promise<
    Awaited<ReturnType<typeof import('../host/session-host').restartSessionHost>>
  > => servedByController('nodes.restart_session_host'),
)

/* ── the gateway: providers' models and the sync ──────────────────────── */

const nodeProvider = asValidator(
  withMessage(
    obj({
      id: nodeIdField,
      kind: withMessage(is(isProviderKind, 'a provider kind'), 'kind is not a provider kind'),
    }),
    'expected a node id',
  ),
)

/** What a node's provider serves, with each model as the operator's policy leaves it. */
export const fetchProviderModelsFn = readFn.validator(nodeProvider).handler(
  async (): Promise<{
    reachable: boolean
    error: string | null
    version: string | null
    models: (ProviderModel & ResolvedModel & { loaded: boolean; defaultAlias: string })[]
  }> => servedByController('nodes.provider_models'),
)

/** The last gateway sync's summary, for the line under the models table. */
export const fetchGatewaySyncFn = readFn.handler(
  async (): Promise<
    Awaited<ReturnType<typeof import('../host/gateway-sync').readLastGatewaySync>>
  > => servedByController('nodes.gateway_sync'),
)

/** "Sync now": one reconcile, awaited, its summary returned. */
export const runGatewaySyncFn = adminFn.handler(
  async (): Promise<Awaited<ReturnType<typeof import('../host/gateway-sync').syncGateway>>> =>
    servedByController('nodes.run_gateway_sync'),
)

/** This box's own provider policy (subgen): offered or not, and its alias. */
export const fetchBoxProvidersFn = readFn.handler(
  async (): Promise<{ present: boolean; policy: BoxProviderPolicy }> =>
    servedByController('nodes.box_providers'),
)

const boxProviders = (data: unknown): { subgen: { offer: boolean; alias: string } } => {
  if (typeof data !== 'object' || data === null) throw new Error('expected a policy')
  const s = (data as { subgen?: unknown }).subgen
  if (typeof s !== 'object' || s === null) throw new Error('expected subgen')
  const { offer, alias } = s as Record<string, unknown>
  if (typeof offer !== 'boolean') throw new Error('subgen.offer must be true or false')
  if (typeof alias !== 'string') throw new Error('subgen.alias must be text')
  const a = alias.trim().toLowerCase()
  const checked = modelPolicies({ whisper: { alias: a } })
  return { subgen: { offer, alias: checked.whisper?.alias ?? '' } }
}

export const saveBoxProvidersFn = adminFn
  .validator(boxProviders)
  .handler(async (): Promise<{ ok: boolean }> => servedByController('nodes.save_box_providers'))
