import { Link } from '@tanstack/react-router'
import { ScrollText, Settings2 } from 'lucide-react'
import { useState } from 'react'
import type { Run } from '../../host/controller/generated'
import { cn } from '../../lib/cn'
import { num } from '../../lib/format'
import { dayOf, ownerTo, timeOf } from '../../lib/home'
import { logSearch } from '../../lib/log-source'
import {
  byNeed,
  finds,
  isRun,
  RUN_FILTERS,
  type RunFilter,
  runFor,
  runName,
  runWhen,
  STATE,
} from '../../lib/runs'
import { Segmented } from '../controls'
import { Find, useCut } from '../cut'
import { Face, NoRows } from '../home/rows'
import { PlacePage, SidePanel } from '../parts'
import { useNow } from '../poll'
import { Soon } from '../skeleton'
import { useModules } from '../tab-status'
import {
  CELL_NAME,
  CELL_QUIET,
  TABLE,
  TABLE_EMPTY,
  TABLE_HEAD,
  TABLE_LINK,
  TABLE_ROW,
  TABLE_ROW_LINK,
} from '../table'
import { MONO } from '../tokens'
import { Button } from '../ui/button'
import { Dot, Facts } from '../viz'
import { MadeOf } from './made-of'
import { useRuns } from './reads'

// Everything that runs on the server: each app, helper, service, timer and job in one list.

const GRID =
  'grid grid-cols-[minmax(0,1.15fr)_minmax(0,1.6fr)_130px_110px] gap-x-6 max-rail:grid-cols-[minmax(0,1fr)_auto] max-rail:gap-x-3'
const MANY = 24

const bad = (r: Run) => r.state === 'failed' || r.state === 'restarting'

export function RunsLine() {
  const { value, failed } = useRuns()
  if (value === null) return failed ? 'What runs could not be read now' : <Soon w={180} />
  const off = value.runs.filter(bad).length
  const on = value.runs.filter((r) => r.state === 'running' || r.state === 'working').length
  return (
    <span className="inline-flex items-center gap-2">
      <Dot state={off === 0 ? 'ok' : 'bad'} />
      {`${num(on)} running, ${off === 0 ? 'none failed' : `${num(off)} failed`}`}
    </span>
  )
}

export function Running() {
  const { value, failed } = useRuns()
  const now = useNow(true) ?? Date.now()
  const [kind, setKind] = useState<RunFilter>('all')
  const [q, setQ] = useState('')
  const [open, setOpen] = useState<string | null>(null)
  const runs = value?.runs ?? []
  const found = runs.filter((r) => isRun(r, kind) && finds(r, q)).sort(byNeed)
  const { shown: list, more } = useCut(found, MANY, q !== '')
  const at = list.findIndex((r) => key(r) === open)
  const run = list[at]
  return (
    <PlacePage page="/computers/home/running" state={<RunsLine />}>
      <MadeOf of="system" />
      <div className="mb-4 flex flex-wrap items-center justify-between gap-3">
        <Segmented
          label="Which"
          value={kind}
          onChange={setKind}
          options={RUN_FILTERS.map((f) => ({
            ...f,
            count: value === null ? undefined : runs.filter((r) => isRun(r, f.value)).length,
          })).filter((f) => f.value === 'all' || (f.count ?? 0) > 0)}
        />
        <Find value={q} onChange={setQ} />
      </div>
      {value === null ? (
        <NoRows failed={failed} n={8} />
      ) : (
        <>
          <ul className={TABLE} aria-label="Everything that runs">
            <li className={cn(TABLE_HEAD, GRID, 'max-rail:hidden')}>
              <span>Name</span>
              <span>What it is for</span>
              <span className="text-right">Up, or next</span>
              <span>Now</span>
            </li>
            {list.length === 0 && <li className={TABLE_EMPTY}>Nothing here is called that.</li>}
            {list.map((r) => (
              <li
                key={key(r)}
                data-on={key(r) === open || undefined}
                className={cn(
                  TABLE_ROW,
                  TABLE_ROW_LINK,
                  GRID,
                  'items-center data-on:before:bg-raised',
                )}
              >
                <button
                  type="button"
                  className={cn(
                    CELL_NAME,
                    TABLE_LINK,
                    'cursor-pointer border-0 bg-transparent p-0 text-left',
                  )}
                  onClick={() => setOpen(open === key(r) ? null : key(r))}
                >
                  {runName(r)}
                </button>
                <span
                  className={cn(
                    CELL_QUIET,
                    'truncate max-rail:order-3 max-rail:col-span-2 max-rail:whitespace-normal',
                  )}
                >
                  {runFor(r)}
                </span>
                <span className="text-right text-ui tabular-nums max-rail:hidden">
                  {runWhen(r, now)}
                </span>
                <Now r={r} />
              </li>
            ))}
          </ul>
          {more}
        </>
      )}
      {run !== undefined && (
        <RunPanel
          r={run}
          now={now}
          onClose={() => setOpen(null)}
          onStep={(by) => {
            const next = list[at + by]
            if (next !== undefined) setOpen(key(next))
          }}
        />
      )}
    </PlacePage>
  )
}
const key = (r: Run) => `${r.server} ${r.scope} ${r.id}`

function Now({ r }: { r: Run }) {
  const quiet = !bad(r) && r.state !== 'working'
  return (
    <span
      className={cn('inline-flex items-center gap-2 text-ui', quiet && 'text-muted-foreground')}
    >
      {bad(r) && <Dot state="bad" />}
      {r.state === 'working' && <Dot state="run" />}
      {STATE[r.state]}
    </span>
  )
}

const KIND: Record<Run['kind'], string> = {
  always: 'All the time',
  scheduled: 'By the clock',
  start: 'When your home starts',
  deploy: 'After a new version of an app',
  helper: 'Beside an app',
}

function RunPanel({
  r,
  now,
  onClose,
  onStep,
}: {
  r: Run
  now: number
  onClose: () => void
  onStep: (by: 1 | -1) => void
}) {
  const modules = useModules()
  const to = ownerTo(r.owner, modules)
  const moment = (at: number | null) => (at === null ? null : `${dayOf(at, now)}, ${timeOf(at)}`)
  const facts: [string, string | null][] = [
    ['Belongs to', r.owner?.name ?? 'Nothing claims it'],
    ['Runs', KIND[r.kind]],
    ['Started', moment(r.startedAt)],
    [r.state === 'failed' ? 'Failed' : 'So since', moment(r.changedAt)],
    ['Next', moment(r.nextAt)],
    ['Started again by itself', r.restarts > 0 ? `${num(r.restarts)} times` : null],
    ['Container', r.container],
  ]
  return (
    <SidePanel
      title={runName(r)}
      face={<Face owner={r.owner} icon={Settings2} size={40} />}
      state={<Now r={r} />}
      onClose={onClose}
      onStep={onStep}
      actions={
        <>
          {r.logs !== null && (
            <Button asChild>
              <Link to="/logs" search={logSearch(r.logs)}>
                <ScrollText />
                Open its logs
              </Link>
            </Button>
          )}
          {to !== null && (
            <Button asChild variant="outline">
              <Link {...to}>{`Open ${r.owner?.name ?? 'it'}`}</Link>
            </Button>
          )}
        </>
      }
    >
      <p className="m-0 text-body">{runFor(r)}</p>
      {r.why !== null && <p className="m-0 text-body text-danger-ink">{r.why}</p>}
      <Facts
        list
        rows={[
          ...facts.flatMap(([k, v]) => (v === null ? [] : [{ k, v }])),
          { k: 'Its name in the system', v: <span className={MONO}>{r.id}</span> },
        ]}
      />
      {r.logs === null && (
        <p className="m-0 text-muted-foreground text-ui">
          Its lines are private and not shown here.
        </p>
      )}
    </SidePanel>
  )
}
