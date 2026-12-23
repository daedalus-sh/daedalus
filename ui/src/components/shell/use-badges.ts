import { useEffect, useState } from 'react'
import type { RailBadges } from '../../lib/rail-badge'
import { fetchRailBadgesFn } from '../../server/shell'
import { usePoll } from '../poll'

let last: RailBadges | null = null

/** What needs a look, by category, every minute. A failed read keeps the last answer; null before the first. */
export function useBadges(): RailBadges | null {
  const [badges, setBadges] = useState(last)
  const read = () =>
    fetchRailBadgesFn().then(
      (b) => {
        last = b
        setBadges(b)
      },
      () => undefined,
    )
  // biome-ignore lint/correctness/useExhaustiveDependencies: once, then the poll.
  useEffect(() => {
    void read()
  }, [])
  usePoll(read, 60_000, true)
  return badges
}
