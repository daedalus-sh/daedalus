// The Connection board: the server's own lines about its link to Anthropic,
// read back out of Loki for the last fortnight.
import { cn } from '../../lib/cn'
import type { RcEvent } from '../../lib/dashboard/claude'
import { Ago } from '../ago'
import { TABLE } from '../table'
import { TableSection } from '../table-section'
import { EMPTY, FOOT, MONO, ROW, ROW_MAIN, ROW_SIDE } from '../tokens'
import { Chip, type Tone } from '../viz'

const EVENT_TONE: Record<RcEvent['kind'], Tone> = {
  session: 'ok',
  drop: 'warn',
  reconnect: 'ok',
  refresh: 'muted',
  other: 'muted',
}

const EVENT_LABEL: Record<RcEvent['kind'], string> = {
  session: 'Session',
  drop: 'Lost',
  reconnect: 'Back',
  refresh: 'Sign-in',
  other: 'Note',
}

export function ConnectionBoard({ events }: { events: RcEvent[] }) {
  return (
    // A feed of lines, so a table under an out-of-card heading.
    <TableSection title="Connection" aside="Last 14 days">
      {events.length === 0 ? (
        <p className={EMPTY}>
          Nothing in the window. Either Remote Control has been up and connected throughout, or its
          journal has been rotated past. These lines are read back out of Loki.
        </p>
      ) : (
        <ul className={TABLE}>
          {events.slice(0, 14).map((e) => (
            <EventRow key={`${String(e.at)}-${e.text}`} event={e} />
          ))}
        </ul>
      )}
      <p className={FOOT}>
        A <b>drop</b> is Remote Control losing its link to Anthropic and backing off; it retries and
        the sessions survive, so a burst followed by a reconnect is the system working. Bursts
        landing at <span className={MONO}>:00</span> come from this home, not from the network: the
        hourly speed test fills the line for a minute or two.
      </p>
    </TableSection>
  )
}

/** The server's line without the long name it gives a session: the whole line is on the hover. */
const readable = (text: string): string => {
  const t = text
    .replace(/"?session cse_\w+"? \(cse_\w+\)/gi, 'a session')
    .replace(/(\bwork )?cse_\w+ for session cse_\w+/gi, '$1on a session')
    .replace(/\bsession cse_\w+/gi, 'a session')
    .replace(/: a session/, '')
    .replace(/`/g, '')
  return t.charAt(0).toUpperCase() + t.slice(1)
}

function EventRow({ event }: { event: RcEvent }) {
  return (
    <li
      className={cn(
        ROW,
        // A phone: the kind and the time share the first line, the message
        // gets the full width underneath and wraps instead of being cut.
        'grid min-h-11 grid-cols-[4.75rem_minmax(0,1fr)_4.5rem] items-baseline gap-x-4 py-2.5',
        'max-[40rem]:grid-cols-[minmax(0,1fr)_auto] max-[40rem]:gap-y-1',
      )}
    >
      {/* A drop is the one kind worth a colour; the rest are the link's normal
          life and read as a quiet word in their column. */}
      <span className="flex">
        {event.kind === 'drop' ? (
          <Chip tone={EVENT_TONE[event.kind]}>{EVENT_LABEL[event.kind]}</Chip>
        ) : (
          <span className="text-note text-muted-foreground">{EVENT_LABEL[event.kind]}</span>
        )}
      </span>
      <span
        className={cn(
          ROW_MAIN,
          'whitespace-normal! [overflow-wrap:anywhere] max-[40rem]:col-span-2 max-[40rem]:row-start-2',
        )}
        title={event.text}
      >
        {readable(event.text)}
      </span>
      <span className={cn(ROW_SIDE, 'max-w-none text-right whitespace-nowrap')}>
        <Ago at={event.at} />
      </span>
    </li>
  )
}
