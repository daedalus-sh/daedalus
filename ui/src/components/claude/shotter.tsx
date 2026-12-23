import { useState } from 'react'
import { client } from '../../lib/client'
import { cn } from '../../lib/cn'
import type { ShotCounts, ShotRun, ShotterTab } from '../../lib/dashboard/shotter'
import { bytes, DASH, ms, num } from '../../lib/format'
import { whenOf } from '../../lib/home'
import { Segmented } from '../controls'
import { Find, useCut } from '../cut'
import { LogBoard } from '../logs'
import { PageState } from '../parts'
import { useNow } from '../poll'
import { Changelog } from '../release-notes'
import { compareOf, ServiceHead, verdictOf } from '../service-head'
import {
  CELL_NAME,
  CELL_QUIET,
  CELL_SUB,
  TABLE,
  TABLE_EMPTY,
  TABLE_HEAD,
  TABLE_ROW,
} from '../table'
import { MONO } from '../tokens'
import { Dot, Section, Stat, StatStrip } from '../viz'

// Server › Builds › Browser runs: `shot`, the browser without a screen that looks at a page after a
// change. Its runs, the pictures of the newest one, and the browser it uses.

const shotUrl = (run: string, file: string) => client.picture(`shot-run/${run}/${file}`)

/** What a page had wrong underneath, in words; null for a clean one. */
function wrong(c: ShotCounts): string | null {
  const n = (x: number, one: string, many: string) =>
    x === 0 ? [] : [`${num(x)} ${x === 1 ? one : many}`]
  const parts = [
    ...n(c.consoleError + c.pageError, 'error', 'errors'),
    ...n(c.requestFailed, 'request got no answer', 'requests got no answer'),
    ...n(c.http5xx, 'answer 5xx', 'answers 5xx'),
    ...n(c.http4xx, 'answer 4xx', 'answers 4xx'),
  ]
  return parts.length === 0 ? null : parts.join(', ')
}

export function ShotterView({ data }: { data: ShotterTab }) {
  const now = useNow(true)
  const sh = data.shotter
  const gap = data.shotterGap
  const when = sh.updatedAt === null || now === null ? null : whenOf(sh.updatedAt / 1000, now)
  return (
    <>
      <PageState>
        <span className="inline-flex items-center gap-2">
          <Dot state={sh.available ? 'ok' : 'off'} />
          {!sh.available
            ? 'Its runs cannot be read now'
            : when === null
              ? 'It never ran'
              : `Ran last ${/^\d\d:/.test(when) ? `at ${when}` : when.toLowerCase()}`}
        </span>
      </PageState>
      <ServiceHead
        logo="/icon-shotter.svg"
        name="Shotter"
        version={gap.installed}
        versionNote="Playwright, the browser it runs"
        verdict={verdictOf(gap)}
        compare={[
          ...compareOf(gap, 'the version in the image'),
          { k: 'Built on', v: 'playwright:noble', note: 'from Microsoft, with the browser inside' },
        ]}
        lede="A browser without a screen. It looks at a page after a change"
      />
      <StatStrip>
        <Stat label="Runs" value={num(sh.totalRuns)} sub="since it is here" />
        <Stat
          label="Broke off"
          value={num(sh.failedRuns)}
          tone={sh.failedRuns * 4 > sh.totalRuns ? 'warn' : undefined}
          sub="before they were done"
        />
        <Stat label="Kept" value={num(sh.archived)} sub="with their pictures" />
        <Stat label="They take" value={sh.runsBytes === null ? DASH : bytes(sh.runsBytes)} />
      </StatStrip>

      <div className="mt-11 flex flex-col gap-11">
        <Latest latest={sh.latest} />
        <Runs runs={sh.runs} now={now} />
      </div>

      <Changelog
        gap={gap}
        foot={
          <p className="explain">
            The browser comes inside the image of Playwright, so this is the whole story of a new
            version. Two values move together in the file of this module,{' '}
            <span className={MONO}>playwrightVersion</span> and{' '}
            <span className={MONO}>playwrightDigest</span>, and the next Apply builds it anew.
          </p>
        }
      />
      <LogBoard
        source={{ unit: 'shotter-image.service' }}
        title="Its build wrote"
        foot={
          <p className="explain">
            Quiet unless the browser moved. A run does not write here: each keeps its own log beside
            its pictures.
          </p>
        }
        neighbours={[
          {
            source: { unit: 'shotter-prune.service' },
            label: 'Clean up',
            role: 'Removes the oldest runs',
            note: 'Sundays at 04:20. Keeps 30 days and at most 40 runs. You get a mail when it fails.',
          },
        ]}
      />
    </>
  )
}

function Latest({ latest }: { latest: ShotterTab['shotter']['latest'] }) {
  if (latest === null || (latest.shots.length === 0 && latest.log.length === 0)) return null
  return (
    <Section title="What it saw last" aside={nameOf(latest.id)}>
      <div className="flex flex-col gap-3.5">
        {latest.shots.length > 0 && (
          <div className="flex gap-3 overflow-x-auto pb-1">
            {latest.shots.map((f) => (
              <a
                key={f}
                href={shotUrl(latest.id, f)}
                target="_blank"
                rel="noreferrer"
                title="Open the picture"
                aria-label={`${nameOf(latest.id)}, ${f}`}
                className="flex-none"
              >
                <img
                  className="block h-[180px] w-auto rounded-[10px] bg-raised"
                  src={shotUrl(latest.id, f)}
                  alt={`${nameOf(latest.id)}, ${f}`}
                  loading="lazy"
                />
              </a>
            ))}
          </div>
        )}
        {latest.log.length > 0 && (
          <pre className="m-0 max-h-44 overflow-auto rounded-[10px] bg-raised px-3.5 py-2.5 font-mono text-note text-muted-foreground whitespace-pre-wrap">
            {latest.log.map((l) => l.replace(/^\[\d{4}-\d\d-\d\dT[\d:.]+Z\] /, '')).join('\n')}
          </pre>
        )}
        <p className="explain">
          One long page in pieces, each as tall as a screen. Everything of a run, also what the page
          asked for, is shown by <span className={MONO}>shot show {latest.id}</span> on the server.
        </p>
      </div>
    </Section>
  )
}

/** A run's id without its date: 20261223-113425-runners-raw. */
const nameOf = (id: string): string => id.replace(/^\d{8}-\d{6}-/, '')

const GRID = cn(
  'grid items-center gap-x-6 grid-cols-[minmax(0,1fr)_minmax(0,1.2fr)_5rem_5rem_6rem]',
  '@max-[46rem]/table:grid-cols-[minmax(0,1fr)_auto] @max-[46rem]/table:gap-x-3',
)
const WIDE = '@max-[46rem]/table:hidden'
const N = 'text-right tabular-nums'

function Runs({ runs, now }: { runs: ShotRun[]; now: number | null }) {
  const [show, setShow] = useState<'all' | 'wrong'>('all')
  const [q, setQ] = useState('')
  const s = q.trim().toLowerCase()
  const off = (r: ShotRun) => !r.ok || wrong(r.counts) !== null
  const list = runs.filter(
    (r) => (show === 'all' || off(r)) && (s === '' || r.id.toLowerCase().includes(s)),
  )
  const { shown, more } = useCut(list, 12, s !== '')
  return (
    <Section title="Runs" aside={<Find value={q} onChange={setQ} label="Find a run" />}>
      <div>
        <Segmented
          className="mb-3.5 self-start"
          label="Which runs"
          value={show}
          onChange={setShow}
          options={[
            { value: 'all', label: 'All', count: runs.length },
            { value: 'wrong', label: 'With something wrong', count: runs.filter(off).length },
          ]}
        />
        <ul className={TABLE}>
          <li aria-hidden="true" className={cn(GRID, TABLE_HEAD)}>
            <span>Run</span>
            <span className={WIDE}>What was wrong</span>
            <span className={cn(N, WIDE)}>Pictures</span>
            <span className={cn(N, WIDE)}>Took</span>
            <span className={N}>When</span>
          </li>
          {shown.length === 0 && (
            <li className={TABLE_EMPTY}>
              {runs.length === 0 ? 'It never ran' : 'None like that in the last runs'}
            </li>
          )}
          {shown.map((r) => {
            const bad = wrong(r.counts)
            const what = r.ok ? (bad ?? 'Nothing') : `It broke off${bad === null ? '' : `. ${bad}`}`
            return (
              <li key={r.id} className={cn(GRID, TABLE_ROW)} title={r.id}>
                <span className="min-w-0">
                  <span className={cn(CELL_NAME, 'block')}>
                    {r.label === '' ? nameOf(r.id) : r.label}
                  </span>
                  <span className={cn(CELL_SUB, 'hidden @max-[46rem]/table:block')}>{what}</span>
                </span>
                <span
                  className={cn(
                    'truncate',
                    WIDE,
                    !r.ok ? 'text-danger-ink' : bad === null && 'text-muted-foreground',
                  )}
                >
                  {what}
                </span>
                <span className={cn(CELL_QUIET, N, WIDE)}>{num(r.shots)}</span>
                <span className={cn(CELL_QUIET, N, WIDE)}>
                  {r.durationMs === null ? DASH : ms(r.durationMs)}
                </span>
                <span className={cn(CELL_QUIET, N)}>
                  {r.at === null || now === null ? DASH : whenOf(r.at / 1000, now)}
                </span>
              </li>
            )
          })}
        </ul>
        {more}
        <p className="explain">
          What was wrong comes from what the page did, not from how it looks: a page can look right
          over a broken app. An answer 4xx is often one the check asked for on purpose.
        </p>
      </div>
    </Section>
  )
}
