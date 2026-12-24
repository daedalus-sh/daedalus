import type { BrokeTime } from '../host/controller/generated'
import { called } from './called'
import { duration, localDay } from './format'

// What broke, by the day it broke on, in this browser's own days.

export type BrokeDay = { day: string; at: number; times: BrokeTime[] }

/** The last thirty days, the oldest first. */
export function monthOf(times: readonly BrokeTime[], now: number): BrokeDay[] {
  const today = new Date(now)
  return Array.from({ length: 30 }, (_, i) => {
    // From noon: a day of 23 or 25 hours is still one day.
    const at = new Date(
      today.getFullYear(),
      today.getMonth(),
      today.getDate() - (29 - i),
      12,
    ).getTime()
    const day = localDay(at)
    return { day, at, times: times.filter((t) => localDay(t.from * 1000) === day) }
  })
}

/** "Did not answer for 12 min". */
export const howLong = (t: BrokeTime, now: number): string =>
  t.to === null
    ? `Does not answer, for ${duration(now / 1000 - t.from)}`
    : `Did not answer for ${duration(t.to - t.from)}`

/** A service that was away for half an hour is worse than a blink. */
export const badly = (t: BrokeTime, now: number): boolean => (t.to ?? now / 1000) - t.from >= 1800

/** By its own name: one module can hold several services. */
export const nameOf = (t: { name: string; owner: BrokeTime['owner'] }): string =>
  t.owner?.kind === 'app' ? t.owner.name : called(t.name)
