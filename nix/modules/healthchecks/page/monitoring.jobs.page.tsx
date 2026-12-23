import { Segmented } from '@daedalus/ui/components/controls'
import { Find, useCut } from '@daedalus/ui/components/cut'
import { Face } from '@daedalus/ui/components/home/rows'
import { LogBoard } from '@daedalus/ui/components/logs'
import { PageState } from '@daedalus/ui/components/parts'
import { Changelog } from '@daedalus/ui/components/release-notes'
import { useRuns } from '@daedalus/ui/components/server/reads'
import {
  compareOf,
  Open,
  ServiceHead,
  SOURCE_NOTE,
  verdictOf,
} from '@daedalus/ui/components/service-head'
import {
  CELL_NAME,
  CELL_QUIET,
  CELL_SUB,
  TABLE,
  TABLE_EMPTY,
  TABLE_HEAD,
  TABLE_LINK,
  TABLE_ROW,
  TABLE_ROW_LINK,
} from '@daedalus/ui/components/table'
import { MONO } from '@daedalus/ui/components/tokens'
import { Dot, Section } from '@daedalus/ui/components/viz'
import { cn } from '@daedalus/ui/lib/cn'
import { DASH, num, since, until } from '@daedalus/ui/lib/format'
import { jobName } from '@daedalus/ui/lib/jobs'
import { logSearch } from '@daedalus/ui/lib/log-source'
import type { MonitoringData } from '@daedalus/ui/modules/monitoring/data'
import { Link } from '@tanstack/react-router'
import { Clock } from 'lucide-react'
import { useState } from 'react'

// Server › System › Jobs: what runs by the clock, how it ended, and what would tell you if it stopped.

type Jobs = Extract<MonitoringData, { tab: 'jobs' }>
type Job = Jobs['jobs'][number]
type Which = 'all' | 'failed' | 'late'

const failed = (j: Job) => j.result !== null && j.result !== 'success'
const late = (j: Job) =>
  j.slug !== null && (j.status === 'grace' || j.status === 'down' || j.status === null)
const need = (j: Job) => (failed(j) ? 0 : late(j) ? 1 : j.lastRunAgo !== null ? 2 : 3)

const when = (s: number | null): string | null =>
  s === null ? null : s < 45 ? 'Now' : `In ${until(s)}`

/** What a check says of itself, in words. */
const CHECK: Record<string, string> = {
  up: 'On time',
  grace: 'A little late',
  down: 'Late',
  paused: 'Not waited for',
  new: 'Never reported',
}

export default function JobsView({ data: d }: { data: Jobs }) {
  const off = d.jobs.filter(failed).length
  const behind = d.jobs.filter((j) => !failed(j) && late(j)).length
  return (
    <>
      <PageState>
        <span className="inline-flex items-center gap-2">
          <Dot state={off > 0 ? 'bad' : behind > 0 ? 'warn' : 'ok'} />
          {`${num(d.jobs.length)} jobs, ${
            off + behind === 0
              ? 'none failed or late'
              : [off > 0 ? `${num(off)} failed` : null, behind > 0 ? `${num(behind)} late` : null]
                  .filter((x) => x !== null)
                  .join(', ')
          }`}
        </span>
      </PageState>
      <ServiceHead
        logo="/icon-healthchecks.svg"
        name="Healthchecks"
        version={d.running.version}
        versionNote={SOURCE_NOTE[d.running.source]}
        verdict={verdictOf(d.gap)}
        compare={compareOf(d.gap, 'its image: it does not say its own version')}
        lede="Waits for each job to report"
        // `hc`, not `healthchecks`: the address is not called after the service.
        actions={<Open name="Healthchecks" host="hc" />}
      />
      <div className="flex flex-col gap-11">
        <JobList d={d} />
        <Checks d={d} />
        {d.orphaned.length > 0 && (
          <Section title="Never reported">
            <ul className={TABLE} aria-label="Never reported">
              {d.orphaned.map((u) => (
                <li key={u} className={cn(TABLE_ROW, 'flex items-center gap-3')}>
                  <Dot state="bad" />
                  <span className={CELL_NAME}>{jobName(u)}</span>
                  <span className={cn(MONO, 'ml-auto')}>{u}</span>
                </li>
              ))}
            </ul>
            <p className="explain">
              Each should report when it is done, and none ever did: the job never ended well, or
              its report does not arrive.
            </p>
          </Section>
        )}
      </div>
      <Changelog gap={d.gap} />
      <LogBoard
        source={{ container: 'healthchecks' }}
        title="What Healthchecks wrote"
        neighbours={[
          {
            source: { unit: 'hc-ping@.service' },
            label: 'Reports',
            role: 'sends the report of each job that ended well',
            note: 'When a job runs fine and is still late here, it is this that failed.',
          },
        ]}
      />
    </>
  )
}

const GRID = cn(
  'grid items-center gap-x-6',
  'grid-cols-[minmax(0,1.6fr)_minmax(0,1fr)_7rem_6rem_7rem]',
  '@max-[56rem]/table:grid-cols-[minmax(0,1fr)_7rem_6rem_7rem] @max-[56rem]/table:[&>.told]:hidden',
  '@max-[40rem]/table:grid-cols-[minmax(0,1fr)_auto] @max-[40rem]/table:gap-x-3 @max-[40rem]/table:[&>.wide]:hidden',
)

function JobList({ d }: { d: Jobs }) {
  const runs = useRuns().value?.runs
  const [which, setWhich] = useState<Which>('all')
  const [q, setQ] = useState('')
  const words = q.trim().toLowerCase()
  const rows = d.jobs
    .filter((j) => (which === 'failed' ? failed(j) : which === 'late' ? late(j) : true))
    .filter((j) => `${jobName(j.unit)} ${j.unit}`.toLowerCase().includes(words))
    .sort((a, b) => need(a) - need(b))
  const { shown, more } = useCut(rows, 14, words !== '')
  return (
    <section aria-label="Jobs">
      <div className="mb-4 flex flex-wrap items-center justify-between gap-3">
        <Segmented
          label="Which"
          value={which}
          onChange={setWhich}
          options={[
            { value: 'all', label: 'All', count: d.jobs.length },
            { value: 'failed', label: 'Failed', count: d.jobs.filter(failed).length },
            { value: 'late', label: 'Late', count: d.jobs.filter(late).length },
          ]}
        />
        <Find value={q} onChange={setQ} label="Find a job" />
      </div>
      <ul className={TABLE} aria-label="Jobs">
        <li className={cn(GRID, TABLE_HEAD)}>
          <span>Job</span>
          <span className="told">It tells you</span>
          <span className="wide text-right">Last</span>
          <span className="wide text-right">Next</span>
          <span className="@max-[40rem]/table:text-right">It ended</span>
        </li>
        {rows.length === 0 && (
          <li className={TABLE_EMPTY}>
            {words !== ''
              ? 'No job is called that.'
              : which === 'failed'
                ? 'No job failed.'
                : which === 'late'
                  ? 'No job is late.'
                  : 'There is no job.'}
          </li>
        )}
        {shown.map((j) => {
          const unit = `${j.unit}.service`
          const run = runs?.find((r) => r.id === unit)
          const last = j.lastRunAgo === null ? null : since(j.lastRunAgo)
          const next = when(j.nextIn)
          return (
            <li key={j.unit} className={cn(GRID, TABLE_ROW, TABLE_ROW_LINK)}>
              <span className="flex min-w-0 items-center gap-3">
                <Face owner={run?.owner ?? null} icon={Clock} size={26} />
                <span className="min-w-0">
                  <Link
                    to="/logs"
                    search={logSearch({ unit })}
                    title={j.unit}
                    className={cn(CELL_NAME, TABLE_LINK, 'block')}
                  >
                    {jobName(j.unit)}
                  </Link>
                  <span className={cn(CELL_SUB, 'hidden @max-[40rem]/table:block')}>
                    {last === null
                      ? 'Not by the clock'
                      : `${last}${next === null ? '' : `, next ${next.toLowerCase()}`}`}
                  </span>
                </span>
              </span>
              <span className={cn(CELL_QUIET, 'told truncate')}>
                {j.slug === null
                  ? j.email
                    ? 'When it fails'
                    : 'Never'
                  : j.email
                    ? 'When it fails or is late'
                    : 'When it is late'}
              </span>
              <span className={cn(CELL_QUIET, 'wide text-right')}>{last ?? DASH}</span>
              <span className={cn(CELL_QUIET, 'wide text-right')}>{next ?? DASH}</span>
              <Ended j={j} />
            </li>
          )
        })}
      </ul>
      {more}
      <p className="mt-3 mb-0 text-muted-foreground text-note">
        {`${num(d.emailOnly)} of them tell you only when they fail, not when they never ran. ${num(d.unwatchedTimers)} more run by the clock and are not watched.`}
      </p>
    </section>
  )
}

function Ended({ j }: { j: Job }) {
  const bad = failed(j)
  const slow = !bad && late(j)
  return (
    <span
      className={cn(
        'inline-flex items-center gap-2 text-ui @max-[40rem]/table:justify-end',
        !bad && !slow && 'text-muted-foreground',
      )}
    >
      {bad && <Dot state="bad" />}
      {slow && <Dot state="warn" />}
      {bad
        ? j.exitStatus === null || j.exitStatus === 0
          ? 'Failed'
          : `Failed, ${String(j.exitStatus)}`
        : slow
          ? (CHECK[j.status ?? 'new'] ?? 'Late')
          : j.result === 'success'
            ? 'Well'
            : DASH}
    </span>
  )
}

const CHECKS = cn(
  'grid items-center gap-x-6',
  'grid-cols-[minmax(0,1fr)_7rem_7rem_9rem]',
  '@max-[40rem]/table:grid-cols-[minmax(0,1fr)_auto] @max-[40rem]/table:[&>.wide]:hidden',
)

function Checks({ d }: { d: Jobs }) {
  return (
    <Section title="Waited for">
      <ul className={TABLE} aria-label="Waited for">
        <li className={cn(CHECKS, TABLE_HEAD)}>
          <span>Job</span>
          <span className="wide text-right">Last report</span>
          <span className="wide text-right">Next one</span>
          <span className="@max-[40rem]/table:text-right">Now</span>
        </li>
        {d.checks.length === 0 && (
          <li className={TABLE_EMPTY}>
            {d.summary === null ? 'Healthchecks did not answer.' : 'No job is waited for.'}
          </li>
        )}
        {d.checks.map((c) => {
          const due = c.dueIn !== null && c.dueIn < 0 ? 'Overdue' : (when(c.dueIn) ?? DASH)
          return (
            <li key={c.name} title={c.name} className={cn(CHECKS, TABLE_ROW)}>
              <span className="min-w-0">
                <span className={cn(CELL_NAME, 'block')}>
                  {jobName(d.jobs.find((j) => j.slug === c.name)?.unit ?? c.name)}
                </span>
                <span className={cn(CELL_SUB, 'hidden @max-[40rem]/table:block')}>
                  {`${c.lastPingAgo === null ? 'Never reported' : since(c.lastPingAgo)}, ${num(c.pings)} reports`}
                </span>
              </span>
              <span className={cn(CELL_QUIET, 'wide text-right')} title={`${num(c.pings)} reports`}>
                {c.lastPingAgo === null ? DASH : since(c.lastPingAgo)}
              </span>
              <span className={cn(CELL_QUIET, 'wide text-right')}>{due}</span>
              <span className="inline-flex items-center gap-2 text-muted-foreground text-ui @max-[40rem]/table:justify-end">
                {c.status === 'down' && <Dot state="bad" />}
                {c.status === 'grace' && <Dot state="warn" />}
                {CHECK[c.status] ?? c.status}
              </span>
            </li>
          )
        })}
      </ul>
      <p className="explain">
        Each of these reports when it ends well. When a report does not come in time, a mail does:
        this is the only way to see a job that was turned off or never ran at all.
      </p>
    </Section>
  )
}
