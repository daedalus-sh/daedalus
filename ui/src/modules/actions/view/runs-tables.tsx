import { useState } from 'react'
import { Ago } from '../../../components/ago'
import { Segmented } from '../../../components/controls'
import { Find, useCut } from '../../../components/cut'
import {
  CELL_QUIET,
  TABLE,
  TABLE_EMPTY,
  TABLE_HEAD,
  TABLE_LINK,
  TABLE_ROW,
  TABLE_ROW_LINK,
} from '../../../components/table'
import { Section } from '../../../components/viz'
import { cn } from '../../../lib/cn'
import { DASH, num } from '../../../lib/format'
import { placesOf } from '../data/parse'
import type { RunRow } from '../data/runs'
import { type Runs, startedBy } from './runs'
import { Ended, took } from './shared'

const RUN_GRID = cn(
  'grid items-center gap-x-6 @max-[60rem]/table:gap-x-4',
  'grid-cols-[minmax(0,1fr)_minmax(0,1.7fr)_6rem_minmax(0,1.4fr)_4.5rem_6rem]',
  '@max-[46rem]/table:grid-cols-[minmax(0,1fr)_auto] @max-[46rem]/table:gap-y-0.5',
)
const WIDE = '@max-[46rem]/table:hidden'

/** The runs, the ones that go first; or only what failed, with the step that did it. */
export function Lately({ d }: { d: Runs }) {
  const [only, setOnly] = useState<'all' | 'failed'>('all')
  const [q, setQ] = useState('')
  const live = new Set(d.running.map((r) => r.id))
  const all =
    only === 'failed' ? d.failures : [...d.running, ...d.recent.filter((r) => !live.has(r.id))]
  const like = q.trim().toLowerCase()
  const found = all.filter((r) =>
    `${r.repo} ${r.workflow} ${r.branch ?? ''}`.toLowerCase().includes(like),
  )
  const { shown, more } = useCut(found, 12, like !== '')
  return (
    <Section title="Lately" aside={<Find value={q} onChange={setQ} label="Find a run" />}>
      <div>
        <Segmented
          label="Which runs"
          value={only}
          onChange={setOnly}
          options={[
            { value: 'all', label: 'Everything' },
            { value: 'failed', label: 'Failed', count: d.failures.length },
          ]}
          className="mb-3.5 self-start"
        />
        <ul className={TABLE} aria-label="Runs">
          <li className={cn(RUN_GRID, TABLE_HEAD, WIDE)}>
            <span>Project</span>
            <span>What</span>
            <span>How it went</span>
            <span>Ran on</span>
            <span className="text-right">Took</span>
            <span className="text-right">When</span>
          </li>
          {shown.length === 0 && (
            <li className={TABLE_EMPTY}>
              {like !== ''
                ? 'No run is called that.'
                : only === 'failed'
                  ? `Nothing failed in ${num(d.windowDays)} days.`
                  : `Nothing ran in ${num(d.windowDays)} days.`}
            </li>
          )}
          {shown.map((r) => (
            <Run key={r.id} r={r} />
          ))}
        </ul>
        {more}
      </div>
    </Section>
  )
}

function Run({ r }: { r: RunRow }) {
  const branch = r.branch === null || r.branch === 'main' ? null : r.branch
  const about = [startedBy(r.event), branch, r.sha7, r.actor].filter((x) => x !== null).join(', ')
  return (
    <li className={cn(RUN_GRID, TABLE_ROW, TABLE_ROW_LINK)} title={about}>
      <a
        href={r.url}
        target="_blank"
        rel="noreferrer"
        className={cn(TABLE_LINK, 'truncate font-semibold text-foreground')}
      >
        {r.repo}
      </a>
      <span className="min-w-0 @max-[46rem]/table:order-3 @max-[46rem]/table:text-muted-foreground">
        <span className="[overflow-wrap:anywhere]">{r.workflow}</span>
        {branch !== null && <span className="text-muted-foreground">{`, ${branch}`}</span>}
        {r.failed !== null && (
          <span className="block text-muted-foreground text-note [overflow-wrap:anywhere]">
            {r.failed.step === null ? r.failed.job : `${r.failed.job}: ${r.failed.step}`}
          </span>
        )}
      </span>
      <span className="@max-[46rem]/table:order-2 @max-[46rem]/table:text-right">
        <Ended status={r.status} conclusion={r.conclusion} />
      </span>
      <span className={cn(CELL_QUIET, WIDE)} title={r.ranOn.join(', ')}>
        {placesOf(r.ranOn).join(', ') || DASH}
      </span>
      <span className={cn(CELL_QUIET, 'text-right', WIDE)}>{took(r.seconds)}</span>
      <span className={cn(CELL_QUIET, 'text-right @max-[46rem]/table:order-4')}>
        <Ago at={r.createdAt} />
      </span>
    </li>
  )
}

const TALLY_GRID = cn(
  'grid items-center gap-x-4 grid-cols-[minmax(0,1fr)_3rem_3.5rem_5.5rem]',
  '@max-[26rem]/table:grid-cols-[minmax(0,1fr)_auto]',
)

type Counted = {
  name: string
  note?: string | undefined
  url?: string
  runs: number
  failed: number
  p50: number | null
}

export function Tally({
  title,
  rows,
  quiet,
}: {
  title: string
  rows: Counted[]
  quiet?: string[]
}) {
  const { shown, more } = useCut(rows, 8)
  const thin = '@max-[26rem]/table:hidden'
  return (
    <Section title={title}>
      <div>
        <ul className={TABLE} aria-label={title}>
          <li className={cn(TALLY_GRID, TABLE_HEAD, thin)}>
            <span>Name</span>
            <span className="text-right">Runs</span>
            <span className="text-right">Failed</span>
            <span className="text-right">Usually</span>
          </li>
          {rows.length === 0 && <li className={TABLE_EMPTY}>Nothing ran.</li>}
          {shown.map((r) => (
            <li
              key={`${r.name} ${r.note ?? ''}`}
              className={cn(TALLY_GRID, TABLE_ROW, r.url !== undefined && TABLE_ROW_LINK)}
            >
              <span className="min-w-0">
                {r.url === undefined ? (
                  <span className="block truncate font-semibold">{r.name}</span>
                ) : (
                  <a
                    href={r.url}
                    target="_blank"
                    rel="noreferrer"
                    className={cn(TABLE_LINK, 'block truncate font-semibold text-foreground')}
                  >
                    {r.name}
                  </a>
                )}
                {r.note !== undefined && (
                  <span className="block truncate text-muted-foreground text-note">{r.note}</span>
                )}
              </span>
              <span className="hidden text-right text-muted-foreground tabular-nums @max-[26rem]/table:block">
                {`${num(r.runs)} runs${r.failed > 0 ? `, ${num(r.failed)} failed` : ''}`}
              </span>
              <span className={cn(CELL_QUIET, 'text-right', thin)}>{num(r.runs)}</span>
              <span className={cn(CELL_QUIET, 'text-right', thin)}>
                {r.failed === 0 ? DASH : num(r.failed)}
              </span>
              <span className={cn(CELL_QUIET, 'text-right', thin)}>{took(r.p50)}</span>
            </li>
          ))}
        </ul>
        {more}
        {quiet !== undefined && quiet.length > 0 && (
          <p className="m-0 mt-3 text-muted-foreground text-note">
            {`Nothing ran in ${quiet.join(', ')}.`}
          </p>
        )}
      </div>
    </Section>
  )
}
