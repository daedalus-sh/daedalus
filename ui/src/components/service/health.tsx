import { Link } from '@tanstack/react-router'
import { type ReactNode, useMemo } from 'react'
import type {
  HealthDay,
  HealthDays,
  Place,
  Run,
  ServiceCopies,
} from '../../host/controller/generated'
import { bytes } from '../../lib/format'
import { dayOf, timeOf } from '../../lib/home'
import { fetchCopies, fetchHealth, fetchRuns } from '../../server/runs'
import { Ago } from '../ago'
import { NoRows } from '../home/rows'
import { type Live, live } from '../live'
import { useNow } from '../poll'
import { type Day, Days, Dot, type DotState, FACT, Section, Trend } from '../viz'
import { Count } from '../viz/stats'
import { PartOf } from './parts'

/** Everything that runs, and when each was copied: shared by all who ask. */
export const useRuns = live(fetchRuns, 30_000)
export const useCopies = live(fetchCopies, 300_000)

/** What a service is asked by: the name of its address, and its containers. */
export type Asked = { probe: string | null; containers: readonly string[] }

const READS = new Map<string, () => Live<HealthDays>>()
export function useHealth(a: Asked): Live<HealthDays> {
  const key = JSON.stringify([a.probe, a.containers])
  let use = READS.get(key)
  if (use === undefined) {
    const { probe, containers } = a
    use = live(() => {
      const end = new Date()
      end.setHours(24, 0, 0, 0)
      return fetchHealth({
        data: {
          probe,
          containers: [...containers],
          dayEnd: Math.floor(end.getTime() / 1000),
        },
      })
    }, 60_000)
    READS.set(key, use)
  }
  return use()
}

const WENT: Record<HealthDay['went'], Day['state']> = {
  fine: 'ok',
  short: 'warn',
  long: 'bad',
  unknown: 'none',
}
const minutes = (m: number) =>
  m < 60 ? `${String(m)} min` : `${String(Math.floor(m / 60))} h ${String(m % 60)} min`

const dayNote = (d: HealthDay): string =>
  d.down === null ? 'not measured' : d.down === 0 ? 'no outage' : `down ${minutes(d.down)}`

/**
 * How a service was: thirty days, its copies and restarts, a day of charts, and all it is made of.
 * Keyed by what it asks, so another service starts anew.
 */
export function Health({
  asked,
  runs,
  copies,
  children,
}: {
  asked: Asked
  /** Everything it is made of; null before it was read. */
  runs: readonly Run[] | null
  copies: ServiceCopies | null
  /** What only this service says of its health. */
  children?: ReactNode
}) {
  const h = useHealth(asked)
  const now = useNow(false) ?? Date.now()
  const v = h.value
  const bad = v?.days.filter((d) => d.went === 'short' || d.went === 'long') ?? []
  const restarts = (runs ?? []).reduce((n, r) => n + r.restarts, 0)
  return (
    <PartOf value="all">
      <div className="flex flex-col gap-11">
        {asked.probe !== null && (
          <Section title="Last 30 days" aside={v?.says}>
            {v === null ? (
              <NoRows failed={h.failed} n={1} />
            ) : (
              <div>
                <Days
                  days={v.days.map((d) => ({
                    label: dayOf(d.at, now),
                    state: WENT[d.went],
                    note: dayNote(d),
                  }))}
                />
                <p className="mt-1.5 mb-0 flex justify-between text-muted-foreground text-note">
                  <span>{v.days[0] === undefined ? '' : dayOf(v.days[0].at, now)}</span>
                  <span>Today</span>
                </p>
              </div>
            )}
            {bad.length > 0 && (
              <dl className="m-0">
                {bad.reverse().map((d) => (
                  <Fact key={d.at} k={dayOf(d.at, now)}>
                    Down for {minutes(d.down ?? 0)}
                  </Fact>
                ))}
              </dl>
            )}
          </Section>
        )}
        <dl className="m-0">
          {copies !== null && (
            <Fact k="Last copy">
              {copies.lastAt === null ? (
                <span title={copies.says}>Not copied</span>
              ) : (
                <Ago at={copies.lastAt * 1000} />
              )}
            </Fact>
          )}
          {runs !== null && runs.length > 0 && (
            <Fact k="Started again by itself">
              {restarts === 0 ? 'Never' : restarts === 1 ? 'Once' : `${String(restarts)} times`}
            </Fact>
          )}
          <Fact k="Asked whether it is up">
            {asked.probe === null ? 'No, it has no page of its own' : 'Every 15 seconds'}
          </Fact>
        </dl>
        <Charts value={v} failed={h.failed} />
        {copies !== null && copies.places.length > 0 && <Copies places={copies.places} />}
        <MadeOf runs={runs} />
        {children}
      </div>
    </PartOf>
  )
}

function Fact({ k, children }: { k: string; children: ReactNode }) {
  return (
    <div className={FACT}>
      <dt>{k}</dt>
      <dd className="m-0 text-right text-muted-foreground tabular-nums">{children}</dd>
    </div>
  )
}

/* ── a day of figures ─────────────────────────────────────────────────── */

const few = (n: number) =>
  n >= 10 || n === 0 ? n.toFixed(0) : n >= 1 ? n.toFixed(1) : n < 0.01 ? 'under 0.01' : n.toFixed(2)
const CHARTS = [
  { key: 'answers', title: 'Answers in', say: (n: number) => `${few(n)} ms` },
  { key: 'requests', title: 'Requests', say: (n: number) => `${few(n)} a minute` },
  { key: 'memory', title: 'Memory', say: (n: number) => bytes(n) },
  { key: 'cpu', title: 'Processor', say: (n: number) => `${few(n)}%` },
] as const

function Charts({ value, failed }: { value: HealthDays | null; failed: boolean }) {
  if (value === null)
    return failed ? (
      <NoRows failed />
    ) : (
      <div aria-hidden="true" className="h-[132px] rounded-xl bg-raised" />
    )
  const shown = CHARTS.flatMap((c) => {
    const all = value.hours[c.key] ?? []
    const read = all.flatMap((n, i) => (n === null ? [] : [{ n, ago: 1 - i / (all.length - 1) }]))
    return read.length > 1 ? [{ ...c, read, line: read.map((r) => r.n) }] : []
  })
  const now = Date.now() / 1000
  if (shown.length === 0) return null
  return (
    <div className="grid grid-cols-2 gap-x-10 gap-y-9 @max-[40rem]/page:grid-cols-1">
      {shown.map((c) => (
        <section key={c.key} className="min-w-0">
          <header className="mb-2.5 flex items-baseline justify-between gap-3">
            <h2 className="m-0 font-semibold text-body">
              {c.title}{' '}
              <span className="ml-1.5 font-normal text-muted-foreground tabular-nums">
                {c.say(c.line.at(-1) ?? 0)}
              </span>
            </h2>
            <span className="text-muted-foreground text-note tabular-nums">
              Peak {c.say(Math.max(...c.line))}
            </span>
          </header>
          <Trend
            values={c.line}
            say={(n, i) => `${timeOf(now - (c.read[i]?.ago ?? 0) * 86_400)}: ${c.say(n)}`}
          />
          <p className="mt-1.5 mb-0 flex justify-between text-muted-foreground text-note">
            <span>24 hours ago</span>
            <span>Now</span>
          </p>
        </section>
      ))}
    </div>
  )
}

/* ── its copies, its parts ────────────────────────────────────────────── */

/** Where a copy is, by its path, is in the row's tip. */
const plain = (says: string) =>
  says
    .replace(/`/g, '')
    .replace(/ in [\w-]+\/\S+/, '')
    .replace(/\.$/, '')

const KEEPS: Record<Place['what'], string> = {
  files: 'Its files',
  library: 'Its library',
  database: 'Its database',
  objects: 'Its uploads',
}

/** Two of a kind are told apart by their folder. */
const keeps = (p: Place, all: readonly Place[]) => {
  const folder = p.paths[0]?.split('/').at(-1)
  return folder === undefined || all.filter((x) => x.what === p.what).length < 2
    ? KEEPS[p.what]
    : `${KEEPS[p.what]}, ${folder}`
}

function Copies({ places }: { places: readonly Place[] }) {
  return (
    <Section title="Copies">
      <dl className="-my-2 m-0">
        {places.map((p) => (
          <div
            key={`${p.what} ${p.dataset ?? ''} ${p.paths.join()}`}
            className={FACT}
            title={[...p.paths, p.dataset, p.mirror].filter((x) => x !== null).join('\n')}
          >
            <dt>{keeps(p, places)}</dt>
            <dd className="m-0 text-muted-foreground">{plain(p.says)}</dd>
          </div>
        ))}
      </dl>
    </Section>
  )
}

const IS: Record<Run['state'], readonly [DotState, string]> = {
  running: ['ok', 'Running'],
  working: ['run', 'Starting'],
  done: ['off', 'Finished'],
  idle: ['off', 'Waits'],
  off: ['bad', 'Stopped'],
  restarting: ['bad', 'Keeps stopping'],
  failed: ['bad', 'Failed'],
}

/** All it is made of: each container and each job, how it is, and its log. */
export function MadeOf({ runs }: { runs: readonly Run[] | null }) {
  const sorted = useMemo(
    () =>
      [...(runs ?? [])].sort(
        (a, b) =>
          Number(a.container === null) - Number(b.container === null) || a.id.localeCompare(b.id),
      ),
    [runs],
  )
  if (runs !== null && runs.length === 0) return null
  return (
    <Section
      id="everything"
      title={
        <>
          Parts and logs
          {runs !== null && <Count n={runs.length} />}
        </>
      }
    >
      {runs === null ? (
        <NoRows failed={false} />
      ) : (
        <ul className="m-0 list-none p-0">
          {sorted.map((r) => (
            <PartRow key={r.id} r={r} />
          ))}
        </ul>
      )}
    </Section>
  )
}

function PartRow({ r }: { r: Run }) {
  const [dot, word] = IS[r.state]
  const at = r.changedAt ?? r.startedAt
  const inner = (
    <>
      <Dot state={dot} />
      <span className="min-w-0 flex-1">
        <span className="block truncate font-mono text-ui">
          {r.container ?? r.id.replace(/\.(service|timer)$/, '')}
        </span>
        {r.says !== '' && r.container === null && (
          <span className="block truncate text-muted-foreground text-note" title={r.says}>
            {plain(r.says)}
          </span>
        )}
      </span>
      <span className="flex-none text-muted-foreground text-ui">
        {word}
        {at !== null && (
          <span className="max-rail:hidden">
            {r.state === 'running' ? ', started ' : ', '}
            <Ago at={at * 1000} />
          </span>
        )}
      </span>
    </>
  )
  const ROW = 'flex min-h-11 items-center gap-3 py-1.5 text-foreground no-underline'
  return (
    <li className="border-border border-t first:border-t-0">
      {r.logs === null ? (
        <span className={ROW}>{inner}</span>
      ) : (
        <Link to="/logs" search={r.logs} className={`${ROW} hover:underline`} title="Open its log">
          {inner}
        </Link>
      )}
    </li>
  )
}
