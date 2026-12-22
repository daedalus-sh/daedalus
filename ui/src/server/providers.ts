// Generated from agent/controller-core/src/operations/ (agent/gate.sh gen). Do not edit.
import { operation } from '../lib/operation'
import type {
  ActionOutcome,
  ModelActionResult,
  ProviderKind,
  Result,
  VersionGap,
} from '../lib/operation-types'

export const setProviderAlwaysOnFn = operation<
  { machine: string; on: boolean },
  Result<null>
>('provider.always_on', 'W')

export const installProviderFn = operation<
  { machine: string; version?: string },
  ModelActionResult
>('provider.install', 'W')

export const powerProviderFn = operation<
  { machine: string; wanted: 'stop' | 'start' },
  ModelActionResult
>('provider.power', 'W')

export const loadProviderModelFn = operation<
  { pinned: boolean; replacing?: string | null; kind: ProviderKind; machine: string; model: string },
  ModelActionResult
>('providers.load_provider_model', 'W')

export const fetchProviderActionFn = operation<
  { machine: string; request: string },
  ActionOutcome | null
>('providers.provider_action', 'R')

export const fetchProviderNotesFn = operation<
  { installed: string | null },
  VersionGap
>('providers.provider_notes', 'R')

export const unloadProviderModelFn = operation<
  { kind: ProviderKind; machine: string; model: string },
  ModelActionResult
>('providers.unload_provider_model', 'W')
