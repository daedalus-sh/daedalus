import { useEffect, useSyncExternalStore } from 'react'
import { useLink } from '../lib/client/link'
import { usePoll } from './poll'

/** `value` is the last answer, null before the first; `failed` says the newest read did not work. */
export type Live<T> = { value: T | null; failed: boolean }

/**
 * A read several parts of a page share: asked once for all of them, again every `ms` and when the
 * server is back. A failed read keeps the last answer.
 */
export function live<T>(read: () => Promise<T>, ms: number): () => Live<T> {
  let now: Live<T> = { value: null, failed: false }
  let asked = 0
  let asking: Promise<void> | undefined
  const listeners = new Set<() => void>()
  const say = (next: Live<T>) => {
    now = next
    for (const l of listeners) l()
  }
  const ask = (again: boolean): Promise<void> => {
    if (asking === undefined && !again && Date.now() - asked < ms * 0.9) return Promise.resolve()
    asked = Date.now()
    asking ??= read()
      .then(
        (value) => say({ value, failed: false }),
        () => say({ ...now, failed: true }),
      )
      .finally(() => {
        asking = undefined
      })
    return asking
  }
  const subscribe = (l: () => void) => {
    listeners.add(l)
    return () => {
      listeners.delete(l)
    }
  }
  let returned = 0
  return () => {
    const { returns } = useLink()
    useEffect(() => {
      const back = returned !== returns
      returned = returns
      void ask(back)
    }, [returns])
    usePoll(() => ask(false), ms, true)
    return useSyncExternalStore(
      subscribe,
      () => now,
      () => now,
    )
  }
}
