import { useEffect, useSyncExternalStore } from 'react'
import { useLink } from '../lib/client/link'
import { usePoll } from './poll'
import { useWait } from './together'

/** `value` is the last answer, null before the first; `failed` says the newest read did not work. */
export type Live<T> = { value: T | null; failed: boolean }

/**
 * A read several parts of a page share: asked once for all of them, again every `ms` and when the
 * server is back. A failed read keeps the last answer.
 */
export function shared<T>(read: () => Promise<T>, ms: number) {
  let now: Live<T> = { value: null, failed: false }
  let asked = 0
  let asking: Promise<void> | undefined
  let late = false
  const listeners = new Set<() => void>()
  const say = (next: Live<T>) => {
    now = next
    for (const l of listeners) l()
  }
  const ask = (again: boolean): Promise<void> => {
    if (asking !== undefined) {
      // It began before the server was back, and may end with the old connection.
      late ||= again
      return asking
    }
    if (!again && Date.now() - asked < ms * 0.9) return Promise.resolve()
    asked = Date.now()
    asking = read()
      .then(
        (value) => say({ value, failed: false }),
        () => say({ ...now, failed: true }),
      )
      .finally(() => {
        asking = undefined
        if (late) {
          late = false
          return ask(true)
        }
        return undefined
      })
    return asking
  }
  const subscribe = (l: () => void) => {
    listeners.add(l)
    return () => {
      listeners.delete(l)
    }
  }
  return { ask, subscribe, now: () => now }
}

/** That read as a hook, for every part that shows it; `again` asks at once, after a change. */
export function live<T>(
  read: () => Promise<T>,
  ms: number,
): (() => Live<T>) & { again: () => Promise<void> } {
  const { ask, subscribe, now } = shared(read, ms)
  let returned = 0
  const useLast = () => {
    const { returns } = useLink()
    useEffect(() => {
      const back = returned !== returns
      returned = returns
      void ask(back)
    }, [returns])
    usePoll(() => ask(false), ms, true)
    const last = useSyncExternalStore(subscribe, now, now)
    useWait(last.value === null && !last.failed)
    return last
  }
  return Object.assign(useLast, { again: () => ask(true) })
}
