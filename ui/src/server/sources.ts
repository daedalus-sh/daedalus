// Generated from agent/controller-core/src/operations/ (agent/gate.sh gen). Do not edit.
import { operation } from '../lib/operation'
import type {
  Result,
  Source,
  SourceFound,
  SourceKind,
  SourceModel,
} from '../lib/operation-types'

export const addSourceFn = operation<
  { kind: SourceKind; name: string; base: string | null; key: string; every: boolean; chosen: string[] },
  Result<{ id: string }>
>('sources.add', 'W')

export const changeSourceFn = operation<
  { id: string; name: string; every: boolean; chosen: string[] },
  Result<null>
>('sources.change', 'W')

export const checkSourceFn = operation<
  { kind: SourceKind; base: string | null; key: string },
  Result<SourceFound>
>('sources.check', 'W')

export const replaceSourceKeyFn = operation<
  { id: string; key: string },
  Result<null>
>('sources.key', 'W')

export const fetchSources = operation<
  undefined,
  Source[] | null
>('sources.list', 'R')

export const fetchSourceModels = operation<
  { id: string },
  SourceModel[]
>('sources.models', 'R')

export const removeSourceFn = operation<
  { id: string },
  Result<null>
>('sources.remove', 'W')

export const switchSourceFn = operation<
  { id: string; on: boolean },
  Result<null>
>('sources.switch', 'W')

export const trySourceFn = operation<
  { id: string },
  Result<{ model: string }>
>('sources.try', 'W')
