// Generated from agent/controller-core/src/operations/ (agent/gate.sh gen). Do not edit.
import { operation } from '../lib/operation'
import type {
  EngineUpdateStatus,
  ImageUpdateStatus,
  NixosRelease,
  PinOutcome,
  QueueItem,
  RootAnswer,
  UpdateNotes,
  UpdateOutcome,
} from '../lib/operation-types'

export const requestEngineUpdateFn = operation<
  undefined,
  PinOutcome
>('engine.update', 'W')

export const requestImageUpdateFn = operation<
  { targets: { container: string; toTag?: string }[]; confirm?: string[]; reviewed?: { container: string; toTag: string | null; tag: string; lockstep: string[]; ceremony: string | null; typed: string }[] },
  UpdateOutcome
>('image.update', 'W')

export const fetchUpdateNotes = operation<
  { container: string },
  UpdateNotes
>('updates.changelog', 'R')

export const checkUpdatesFn = operation<
  undefined,
  RootAnswer
>('updates.check', 'W')

export const fetchEngineUpdateStatus = operation<
  undefined,
  EngineUpdateStatus
>('updates.engine_update_status', 'R')

export const fetchImageUpdateStatus = operation<
  undefined,
  ImageUpdateStatus
>('updates.image_update_status', 'R')

export const fetchNixosRelease = operation<
  undefined,
  NixosRelease
>('updates.nixos_release', 'R')

export const queueUpdateFn = operation<
  { container: string; toTag: string | null; tag: string; lockstep: string[]; ceremony: string | null; typed: string },
  QueueItem[]
>('updates.queue_add', 'W')

export const clearUpdateQueueFn = operation<
  { completed?: { container: string; toTag: string | null; tag: string; lockstep: string[]; ceremony: string | null; typed: string }[] },
  QueueItem[]
>('updates.queue_clear', 'W')

export const unqueueUpdateFn = operation<
  { container: string },
  QueueItem[]
>('updates.queue_remove', 'W')
