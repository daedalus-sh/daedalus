import { memo } from 'react'
import { cn } from '../../lib/cn'
import { num } from '../../lib/format'
import { LEVELS } from '../../lib/log-format'
import { type Folded, type Repeat, secondsOf, type Told } from '../../lib/log-lines'
import type { LogSource } from '../../lib/log-source'
import { Face } from '../home/rows'
import { highlight } from './record'
import { clockAt, instantOf, secondAt } from './times'
import { type LogOwner, useWho } from './who'

const ROW =
  'relative isolate flex w-full cursor-pointer items-baseline gap-2.5 border-0 bg-transparent p-0 text-left text-foreground outline-none before:absolute before:-inset-x-3 before:inset-y-0 before:-z-10 before:rounded-lg before:bg-raised before:opacity-0 hover:before:opacity-100 focus-visible:before:opacity-100'

const inkOf = (r: Told) =>
  r.level === 'error' || r.level === 'fatal'
    ? 'text-danger-ink'
    : r.level === 'debug' || r.level === 'trace'
      ? 'text-muted-foreground'
      : undefined

/** The dot of a line that is not well; a well one has only its place. */
const LevelDot = ({ r }: { r: Told }) => (
  <span className="inline-flex w-2 flex-none self-center">
    {LEVELS[r.level].dot !== null && (
      <span
        title={LEVELS[r.level].label}
        className={cn('size-[7px] rounded-full', LEVELS[r.level].dot)}
      >
        <span className="sr-only">{LEVELS[r.level].label}</span>
      </span>
    )}
  </span>
)

const Times = ({ n }: { n: number }) =>
  n > 1 ? (
    <span
      title={`${num(n)} times in a row`}
      className="flex-none self-center rounded-full bg-raised px-1.5 text-axis text-muted-foreground tabular-nums"
    >
      ×{num(n)}
    </span>
  ) : null

/** One line. On a phone the time and the name stand over it. */
export const LogLine = memo(function LogLine({
  row,
  times = 1,
  who,
  find,
  on,
  onOpen,
}: {
  row: Told
  /** How often it stands there in a row. */
  times?: number
  /** Null where every line is from the same. */
  who: LogOwner | null
  find: string
  on: boolean
  onOpen: (id: number) => void
}) {
  const say = find !== '' && !row.say.includes(find) ? row.line : row.say
  return (
    <li>
      <button
        type="button"
        data-row=""
        aria-pressed={on}
        onClick={() => onOpen(row.id)}
        className={cn(
          ROW,
          'min-h-7 py-1 max-rail:min-h-11 max-rail:flex-wrap max-rail:gap-y-0 max-rail:py-2',
          on && 'before:opacity-100',
        )}
      >
        <time
          title={instantOf(row.atNs)}
          className="flex-none font-mono text-muted-foreground text-note tabular-nums"
        >
          {secondAt(secondsOf(row.atNs))}
        </time>
        <LevelDot r={row} />
        {who !== null && (
          <span className="flex w-[118px] flex-none items-center gap-2 self-center max-rail:w-auto max-rail:min-w-0 max-rail:flex-1">
            <Face owner={who.owner} icon={who.icon} size={16} />
            <span className="min-w-0 truncate font-medium text-note" title={who.name}>
              {who.name}
            </span>
          </span>
        )}
        <span
          className={cn(
            'min-w-0 flex-1 truncate font-mono text-note max-rail:order-last max-rail:line-clamp-3 max-rail:basis-full max-rail:whitespace-normal max-rail:[overflow-wrap:anywhere]',
            inkOf(row),
          )}
        >
          <bdi>{highlight(say, find)}</bdi>
        </span>
        <Times n={times} />
      </button>
    </li>
  )
})

/** A kind of line: how often, whose, and when last. */
function RepeatRow({
  r,
  who,
  on,
  onOpen,
}: {
  r: Repeat
  who: LogOwner | null
  on: boolean
  onOpen: () => void
}) {
  return (
    <li className="border-border border-t first:border-t-0">
      <button
        type="button"
        data-row=""
        aria-pressed={on}
        onClick={onOpen}
        className={cn(
          ROW,
          'min-h-12 items-center gap-3 py-2 max-rail:min-h-[58px]',
          on && 'before:opacity-100',
        )}
      >
        <LevelDot r={r.row} />
        <b className="w-10 flex-none text-right font-semibold text-ui tabular-nums">
          {num(r.times)}
        </b>
        {who !== null && <Face owner={who.owner} icon={who.icon} size={24} />}
        <span className="min-w-0 flex-1">
          <span className={cn('block truncate font-mono text-note', inkOf(r.row))}>
            {r.row.say}
          </span>
          <span className="block truncate text-muted-foreground text-note">
            {who === null ? '' : `${who.name}, `}
            {`${who === null ? 'Last' : 'last'} at ${clockAt(r.last)}`}
          </span>
        </span>
      </button>
    </li>
  )
}

/** The lines, or the kinds of line where `runs` is null; the newest or the most told first. */
export function Listed({
  runs,
  kinds,
  source,
  find,
  open,
  onOpen,
  busy,
}: {
  runs: readonly Folded[] | null
  kinds: readonly Repeat[]
  source: LogSource
  find: string
  open: number | string | null
  onOpen: (one: number | string) => void
  busy: boolean
}) {
  const who = useWho()
  const whose = (r: Told) => ('home' in source ? who(r.source ?? source) : null)
  return (
    <ul
      aria-label={runs !== null ? 'Lines, the newest first' : 'Lines that repeat'}
      aria-busy={busy}
      className={cn('m-0 list-none p-0', busy && 'opacity-60')}
    >
      {runs !== null
        ? runs.map(({ row, times }) => (
            <LogLine
              key={row.id}
              row={row}
              times={times}
              who={whose(row)}
              find={find}
              on={open === row.id}
              onOpen={onOpen}
            />
          ))
        : kinds.map((k) => (
            <RepeatRow
              key={k.like}
              r={k}
              who={whose(k.row)}
              on={open === k.like}
              onOpen={() => onOpen(k.like)}
            />
          ))}
    </ul>
  )
}
