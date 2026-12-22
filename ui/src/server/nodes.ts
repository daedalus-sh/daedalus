// Generated from agent/controller-core/src/operations/ (agent/gate.sh gen). Do not edit.
import { operation } from '../lib/operation'
import type {
  BoxProviderPolicy,
  Command,
  CommandOk,
  MachinesData,
  NodePolicy,
  ProviderKind,
  ProviderModel,
  ResolvedModel,
  Result,
  RootAnswer,
  SantreeGrant,
  SessionHostLine,
  SyncSummary,
} from '../lib/operation-types'

export const sendNodeCommandFn = operation<
  { id: string; command: Command },
  CommandOk
>('machine.command', 'W')

export const fetchMachinesFn = operation<
  undefined,
  MachinesData
>('machine.list', 'R')

export const saveNodePolicyFn = operation<
  { id: string; set: NodePolicy; unset: (keyof NodePolicy)[] },
  { ok: boolean }
>('machine.policy', 'W')

export const fetchBoxProvidersFn = operation<
  undefined,
  { present: boolean; policy: BoxProviderPolicy }
>('nodes.box_providers', 'R')

export const forgetNodeFn = operation<
  { id: string },
  { ok: boolean }
>('nodes.forget_node', 'W')

export const fetchGatewaySyncFn = operation<
  undefined,
  SyncSummary | null
>('nodes.gateway_sync', 'R')

export const grantSantreeFn = operation<
  { id: string; fingerprint: string },
  SantreeGrant
>('nodes.grant_santree', 'W')

export const fetchNodesChangeFn = operation<
  undefined,
  string[]
>('nodes.nodes_change', 'R')

export const fetchProviderModelsFn = operation<
  { id: string; kind: ProviderKind },
  { reachable: boolean; error: string | null; version: string | null; models: (ProviderModel & ResolvedModel & { loaded: boolean; defaultAlias: string })[] }
>('nodes.provider_models', 'R')

export const restartSessionHostFn = operation<
  undefined,
  RootAnswer
>('nodes.restart_session_host', 'W')

export const revokeNodeFn = operation<
  { id: string },
  { ok: boolean }
>('nodes.revoke_node', 'W')

export const rotateControllerKeyFn = operation<
  { grace: '1d' | '7d' | '30d' },
  { fingerprint: string; retiresAt: string | null }
>('nodes.rotate_controller_key', 'W')

export const runGatewaySyncFn = operation<
  undefined,
  SyncSummary
>('nodes.run_gateway_sync', 'W')

export const saveAccessoryNameFn = operation<
  { id: string; name: string },
  Result<true>
>('nodes.save_accessory_name', 'W')

export const saveBoxProvidersFn = operation<
  { subgen: { offer: boolean; alias: string } },
  { ok: boolean }
>('nodes.save_box_providers', 'W')

export const fetchSessionHostFn = operation<
  undefined,
  SessionHostLine | null
>('nodes.session_host', 'R')
