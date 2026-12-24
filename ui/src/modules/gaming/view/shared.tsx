// What both servers' tabs draw the same way: the comings and goings, as a
// table under its own heading, and the muted word a reading shows when there
// is nothing to read.

import { Link } from '@tanstack/react-router'
import type { ReactNode } from 'react'
import { DAY_TIME, LocalTime } from '../../../components/ago'
import { NUM_CELL, SECTION_SPAN } from '../../../components/modules/parts'
import { usePart } from '../../../components/service/parts'
import { CELL_QUIET, TABLE, TABLE_HEAD, TABLE_ROW } from '../../../components/table'
import { TableSection } from '../../../components/table-section'
import { EMPTY } from '../../../components/tokens'
import { Dot } from '../../../components/viz'
import { cn } from '../../../lib/cn'

/* Who, what they did, when. The time is the numeric column. */
const EVENTS_GRID =
  'grid grid-cols-[minmax(0,1fr)_6rem_9rem] items-center gap-x-6 @max-[26rem]/table:grid-cols-[minmax(0,1fr)_4.5rem_7.5rem] @max-[26rem]/table:gap-x-3'

type GameEvent = { at: number; who: string; kind: 'join' | 'leave' }

/** On a game's first page: that a newer one is out, and where to move to it. */
export function NewerGame({ id, children }: { id: string; children: ReactNode }) {
  if (usePart() !== 'own') return null
  return (
    <p className="m-0 mb-11 flex items-baseline gap-x-2.5">
      <Dot state="warn" />
      <span>
        {children}{' '}
        <Link
          to="/services/$id"
          params={{ id }}
          search={{ tab: 'changed' }}
          className="relative whitespace-nowrap font-semibold after:absolute after:-inset-3"
        >
          See what is new
        </Link>
      </span>
    </p>
  )
}

/** A KPI with nothing behind it: a small muted word in a slot as tall as the
    figures beside it, so the strip keeps one baseline and the word does not
    read as an error the way a 36px grey one does. */
export function Unknown() {
  return (
    <span className="inline-block text-state leading-[1.76rem] text-muted-foreground font-normal">
      Not known
    </span>
  )
}

/**
 * Arrivals and departures, newest first. An arrival is the reading, so it
 * keeps the text ink; a departure recedes. No chips: every row is one or the
 * other, and colouring both would colour the whole column.
 */
export function EventsSection({
  events,
  window,
  empty,
  children,
}: {
  events: GameEvent[]
  /** The window the log was read over, e.g. "last 7 days". */
  window: string
  empty: string
  /** The explanation, folded under the heading's ⓘ. */
  children?: ReactNode
}) {
  return (
    <TableSection title="Comings and goings" aside={window} className={SECTION_SPAN[12]}>
      {events.length === 0 ? (
        <p className={EMPTY}>{empty}</p>
      ) : (
        <ul className={TABLE}>
          <li className={cn(EVENTS_GRID, TABLE_HEAD)}>
            <span>Player</span>
            <span>What</span>
            <span className={NUM_CELL}>When</span>
          </li>
          {events.map((e) => (
            <li key={`${String(e.at)}-${e.who}-${e.kind}`} className={cn(EVENTS_GRID, TABLE_ROW)}>
              <span className="truncate text-ui text-foreground">{e.who}</span>
              <span
                className={cn(
                  'text-ui',
                  e.kind === 'join' ? 'text-foreground' : 'text-muted-foreground',
                )}
              >
                {e.kind === 'join' ? 'Joined' : 'Left'}
              </span>
              <span className={cn(CELL_QUIET, NUM_CELL)}>
                <LocalTime at={e.at} opts={DAY_TIME} />
              </span>
            </li>
          ))}
        </ul>
      )}
      {children}
    </TableSection>
  )
}
