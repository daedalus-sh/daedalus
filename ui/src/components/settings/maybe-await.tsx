import type { ReactNode } from 'react'
import { GuardedAwait } from '../error'

/**
 * A section drawn from a value that may still be on its way: with null until it lands, then with the
 * value. The same component either way, so the page does not move when it does.
 */
export function MaybeAwait<T>({
  resetKey,
  slot,
  promise,
  render,
}: {
  resetKey: string
  slot: string
  promise: Promise<T> | null
  render: (value: T | null) => ReactNode
}) {
  if (promise === null) return render(null)
  return (
    <GuardedAwait resetKey={resetKey} slot={slot} promise={promise} fallback={render(null)}>
      {(v) => render(v)}
    </GuardedAwait>
  )
}
