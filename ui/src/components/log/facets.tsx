import { type ReactNode, useState } from 'react'
import { cn } from '../../lib/cn'
import { compact, num } from '../../lib/format'
import { type Counts, sum } from '../../lib/log-counts'
import { LEVEL_PICKS, type LevelPick, type Pick1, type Told, tally } from '../../lib/log-lines'
import type { LogSource, Stream } from '../../lib/log-source'
import { Face } from '../home/rows'
import { Dot } from '../viz'
import { useWho } from './who'

const MANY = 9
const ANSWER: Record<string, string> = {
  '1xx': 'Goes on',
  '2xx': 'Fine',
  '3xx': 'Moved',
  '4xx': 'Refused',
  '5xx': 'Failed',
}

/** What there is to choose from: a press shows only that, a second press all again. */
export function Facets({
  counts,
  rows,
  levels,
  onLevels,
  source,
  onSource,
  picks,
  onPicks,
}: {
  counts: Counts | null
  /** The lines that are here, for what only they tell. */
  rows: readonly Told[]
  levels: readonly LevelPick[]
  onLevels: (levels: LevelPick[]) => void
  source: LogSource
  /** Absent where the page is about one log. */
  onSource?: (source: Stream) => void
  picks: readonly Pick1[]
  onPicks: (picks: Pick1[]) => void
}) {
  const who = useWho()
  const [all, setAll] = useState(false)
  const from = onSource === undefined || !('home' in source) ? [] : (counts?.sources ?? [])
  const has = (key: string, value: string) =>
    picks.some((p) => !p.not && p.key === key && p.value === value)
  const flip = (key: string, value: string) =>
    onPicks(
      has(key, value)
        ? picks.filter((p) => p.not || p.key !== key || p.value !== value)
        : [...picks, { key, value, not: false }],
    )
  const local = (key: string, title: string, more?: Record<string, string>) => {
    const found = tally(rows, key)
    for (const p of picks)
      if (!p.not && p.key === key && !found.some(([v]) => v === p.value)) found.push([p.value, 0])
    if (found.length === 0) return null
    if (more !== undefined) found.sort(([a], [b]) => a.localeCompare(b))
    const some = picks.some((p) => !p.not && p.key === key)
    return (
      <Group title={title} note="In the lines below">
        {found.slice(0, 6).map(([v, n]) => (
          <Choice
            key={v}
            on={has(key, v)}
            dim={some && !has(key, v)}
            n={n}
            onClick={() => flip(key, v)}
          >
            {v}
            {more?.[v] !== undefined && (
              <span className="ml-1.5 text-muted-foreground">{more[v]}</span>
            )}
          </Choice>
        ))}
      </Group>
    )
  }
  return (
    <div className="flex flex-col gap-6">
      {counts !== null && (
        <Group title="Level">
          {LEVEL_PICKS.map((l) => {
            const n = sum(counts.levels[l.id])
            const on = levels.includes(l.id)
            if (n === 0 && !on) return null
            return (
              <Choice
                key={l.id}
                on={on}
                dim={levels.length > 0 && !on}
                n={n}
                onClick={() => onLevels(on ? levels.filter((x) => x !== l.id) : [...levels, l.id])}
              >
                <Dot state={l.dot} />
                {l.label}
              </Choice>
            )
          })}
          {levels.length === 0 && sum(counts.levels.other) > 0 && (
            <li className="flex min-h-[30px] items-center gap-2 text-muted-foreground text-ui">
              <span className="min-w-0 flex-1 truncate">Says no level</span>
              <small className="text-note tabular-nums">{compact(sum(counts.levels.other))}</small>
            </li>
          )}
        </Group>
      )}
      {from.length > 0 && (
        <Group title="From">
          {(all ? from : from.slice(0, MANY)).map((s) => {
            const o = who(s.source)
            return (
              <Choice
                key={JSON.stringify(s.source)}
                on={false}
                n={s.lines}
                bad={s.errors}
                onClick={() => onSource?.(s.source as Stream)}
              >
                <Face owner={o.owner} icon={o.icon} size={18} />
                <span className="min-w-0 truncate">{o.name}</span>
              </Choice>
            )
          })}
          {!all && from.length > MANY && (
            <li>
              <button
                type="button"
                className="min-h-[30px] cursor-pointer border-0 bg-transparent p-0 text-muted-foreground text-ui hover:text-foreground max-rail:min-h-11"
                onClick={() => setAll(true)}
              >
                {`${num(from.length - MANY)} more`}
              </button>
            </li>
          )}
          {(counts?.hidden ?? 0) > 0 && (
            <li className="pt-1 text-muted-foreground text-note">
              {`${compact(counts?.hidden)} more lines are private and not shown here.`}
            </li>
          )}
        </Group>
      )}
      {local('answer', 'Answer', ANSWER)}
      {local('asked', 'Asked with')}
    </div>
  )
}

function Group({ title, note, children }: { title: string; note?: string; children: ReactNode }) {
  return (
    <section>
      <h3 className="m-0 mb-1 font-medium text-muted-foreground text-note" title={note}>
        {title}
      </h3>
      <ul className="m-0 list-none p-0">{children}</ul>
    </section>
  )
}

function Choice({
  on,
  dim = false,
  n,
  bad = 0,
  onClick,
  children,
}: {
  on: boolean
  dim?: boolean
  n: number
  bad?: number
  onClick: () => void
  children: ReactNode
}) {
  return (
    <li>
      <button
        type="button"
        aria-pressed={on}
        onClick={onClick}
        className={cn(
          'relative isolate flex min-h-[30px] w-full cursor-pointer items-center gap-2 border-0 bg-transparent p-0 text-left text-foreground text-ui before:absolute before:-inset-x-2 before:inset-y-0 before:-z-10 before:rounded-lg before:bg-raised before:opacity-0 hover:before:opacity-100 max-rail:min-h-11',
          on && 'font-semibold before:opacity-100',
          dim && 'opacity-55',
        )}
      >
        <span className="flex min-w-0 flex-1 items-center gap-2">{children}</span>
        {bad > 0 && (
          <small className="text-danger-ink text-note tabular-nums" title={`${num(bad)} errors`}>
            {compact(bad)}
          </small>
        )}
        <small className="font-normal text-muted-foreground text-note tabular-nums">
          {compact(n)}
        </small>
      </button>
    </li>
  )
}
