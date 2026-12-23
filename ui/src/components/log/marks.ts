import { useMemo } from 'react'
import { lineOf } from '../../lib/home'
import type { Bar } from '../../lib/log-lines'
import type { LogSource } from '../../lib/log-source'
import { useManyEvents } from '../server/reads'
import type { Mark } from './volume'
import { useWho } from './who'

/** What happened to the service of a log in the time of its bars. */
export function useMarks(bars: readonly Bar[], source: LogSource): Mark[] {
  const who = useWho()
  const events = useManyEvents().value?.events
  return useMemo(() => {
    const [a, b] = [bars[0]?.from, bars.at(-1)?.to]
    const owner = who(source).owner
    if (a === undefined || b === undefined || owner === null) return []
    return (events ?? [])
      .filter((e) => e.at >= a && e.at <= b && e.kind !== 'settings')
      .filter((e) => e.about.some((x) => x.owner?.id === owner.id))
      .map((e) => ({ at: e.at, label: lineOf(e).what, bad: e.went === 'failed' }))
  }, [bars, who, source, events])
}
