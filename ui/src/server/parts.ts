// Generated from agent/controller-core/src/operations/ (agent/gate.sh gen). Do not edit.
import { operation } from '../lib/operation'
import type {
  ChosenKind,
  KeptParts,
  KeptPicture,
  PartToSave,
} from '../lib/operation-types'

export const chooseServerPartFn = operation<
  { kind: ChosenKind; id: string | null },
  { ok: boolean }
>('parts.choose', 'W')

export const fetchPartsFn = operation<
  undefined,
  KeptParts
>('parts.list', 'R')

export const removePartFn = operation<
  { id: string },
  { ok: boolean }
>('parts.remove', 'W')

export const removePartPictureFn = operation<
  { id: string },
  { ok: boolean }
>('parts.remove_picture', 'W')

export const savePartFn = operation<
  PartToSave,
  { id: string }
>('parts.save', 'W')

export const setPartPictureFn = operation<
  { id: string; base64: string },
  KeptPicture
>('parts.set_picture', 'W')
