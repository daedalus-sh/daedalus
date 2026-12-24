// How the builds went: the apps as a table, what did not work, how many a day and how long each step takes.

import { Link } from '@tanstack/react-router'
import { sha7 } from '../../lib/build-display'
import { cn } from '../../lib/cn'
import { DASH, ms, num, pct } from '../../lib/format'
import { dayOf } from '../../lib/home'
import { Ago } from '../ago'
import { AppIcon } from '../controls'
import { useCut } from '../cut'
import { Figure, TWO } from '../figure'
import { useManyEvents } from '../server/reads'
import {
  CELL_MONO,
  CELL_QUIET,
  TABLE,
  TABLE_EMPTY,
  TABLE_HEAD,
  TABLE_LINK,
  TABLE_ROW,
  TABLE_ROW_LINK,
} from '../table'
import { BarList, Columns, Dot, Section } from '../viz'
import type { Builder } from './builder'
import { stepName } from './builder-now'

type History = Builder['history']

const APP_GRID = cn(
  'grid items-center gap-x-6',
  'grid-cols-[minmax(0,1.4fr)_minmax(0,1fr)_5rem_7rem_7rem_7rem]',
  '@max-[46rem]/table:grid-cols-[minmax(0,1fr)_auto]',
)
const FAIL_GRID = cn(
  'grid items-center gap-x-6',
  'grid-cols-[minmax(0,14rem)_6rem_minmax(0,1fr)_7rem]',
  '@max-[46rem]/table:grid-cols-[minmax(0,1fr)_auto]',
)
const WIDE = '@max-[46rem]/table:hidden'
const NARROW = 'hidden @max-[46rem]/table:block'

const DAY = 86_400_000

export function AppsBuilt({ h }: { h: History }) {
  // The newest failure of an app that is also its newest build: it is still broken.
  const broken = (a: History['apps'][number]) =>
    h.failures.some((f) => f.app === a.app && a.lastAt !== null && f.at >= a.lastAt)
  const apps = [...h.apps].sort(
    (a, b) =>
      Number(broken(b)) - Number(broken(a)) || (b.lastAt ?? '').localeCompare(a.lastAt ?? ''),
  )
  return (
    <Section
      title="Your apps"
      aside={`${num(h.total)} builds in ${num(h.days)} days${
        h.successRate === null ? '' : `, ${pct(h.successRate * 100)} worked`
      }`}
    >
      <ul className={TABLE} aria-label="Builds by app">
        <li className={cn(APP_GRID, TABLE_HEAD, WIDE)}>
          <span>App</span>
          <span>The last one</span>
          <span className="text-right">Builds</span>
          <span className="text-right">Did not work</span>
          <span className="text-right">Usually takes</span>
          <span className="text-right">When</span>
        </li>
        {apps.length === 0 && <li className={TABLE_EMPTY}>Nothing was built in this time.</li>}
        {apps.map((a) => (
          <li key={a.app} className={cn(APP_GRID, TABLE_ROW, TABLE_ROW_LINK)}>
            <Link
              to="/apps/$name"
              params={{ name: a.app }}
              search={{ tab: 'deployments' }}
              className={cn(TABLE_LINK, 'flex min-w-0 items-center gap-3')}
            >
              <AppIcon name={a.app} hasIcon size={24} />
              <span className="min-w-0">
                <span className="block truncate font-semibold text-foreground">{a.app}</span>
                <span className={cn('text-muted-foreground text-note', NARROW)}>
                  {num(a.total)} {a.total === 1 ? 'build' : 'builds'}, usually {ms(a.medianMs)}
                </span>
              </span>
            </Link>
            <span className="inline-flex items-center gap-2 text-ui @max-[46rem]/table:justify-self-end">
              <Dot state={broken(a) ? 'bad' : 'ok'} />
              {broken(a) ? 'Failed' : 'Worked'}
            </span>
            <span className={cn(CELL_QUIET, 'text-right', WIDE)}>{num(a.total)}</span>
            <span className={cn(CELL_QUIET, 'text-right', WIDE)}>
              {a.failed === 0
                ? DASH
                : `${num(a.failed)}${a.successRate === null ? '' : `, ${pct((1 - a.successRate) * 100)}`}`}
            </span>
            <span className={cn(CELL_QUIET, 'text-right', WIDE)}>{ms(a.medianMs)}</span>
            <span className={cn(CELL_QUIET, 'text-right', WIDE)}>
              {a.lastAt === null ? DASH : <Ago at={a.lastAt} />}
            </span>
          </li>
        ))}
      </ul>
    </Section>
  )
}

export function BuildFigures({ h }: { h: History }) {
  const events = useManyEvents().value
  const builds = (events?.events ?? []).filter((e) => e.kind === 'build')
  const first = Math.min(...(events?.events ?? []).map((e) => e.at)) * 1000
  const now = (events?.checkedAt ?? 0) * 1000
  // Only the days one answer reaches back to: a day that was not read is not a day without a build.
  const days = events === null ? 0 : Math.min(30, Math.max(1, Math.ceil((now - first) / DAY)))
  const points = Array.from({ length: days }, (_, i) => {
    const day = dayOf((now - (days - 1 - i) * DAY) / 1000, now)
    const on = builds.filter((b) => dayOf(b.at, now) === day)
    return {
      label: day,
      value: on.length,
      failed: on.filter((b) => b.went === 'failed').length,
    }
  })
  const steps = h.stages.filter((s) => s.medianMs !== null)
  return (
    <div className={cn(TWO, 'mt-11')}>
      <Figure
        title="Builds a day"
        value={points.length === 0 ? null : `Peak ${num(Math.max(...points.map((p) => p.value)))}`}
        from={points[0]?.label}
        to={points.at(-1)?.label}
      >
        <Columns points={points} empty="Nothing was built lately" />
      </Figure>
      <Figure title="How long each step takes" value={`${ms(h.medianMs)} in all`}>
        <BarList
          items={steps.map((s) => ({
            label: stepName(s.phase),
            value: s.medianMs ?? 0,
            display: `${ms(s.medianMs)}, of ${num(s.count)}`,
          }))}
          empty="No step was timed yet"
        />
        <p className="explain">The middle one of the builds that were timed at that step.</p>
      </Figure>
    </div>
  )
}

export function FailedBuilds({ h }: { h: History }) {
  const { shown, more } = useCut(h.failures, 4)
  if (h.failures.length === 0) return null
  return (
    <Section
      title="What did not work"
      aside={`${num(h.failed)} in ${num(h.days)} days`}
      className="mt-11"
    >
      <div>
        <ul className={TABLE} aria-label="Builds that did not work">
          <li className={cn(FAIL_GRID, TABLE_HEAD, WIDE)}>
            <span>App</span>
            <span>Stopped at</span>
            <span>Why</span>
            <span className="text-right">When</span>
          </li>
          {shown.map((f) => (
            <li key={f.id} className={cn(FAIL_GRID, TABLE_ROW, TABLE_ROW_LINK)}>
              <Link
                to="/apps/$name/builds/$id"
                params={{ name: f.app, id: f.id }}
                className={cn(TABLE_LINK, 'flex min-w-0 items-center gap-3')}
              >
                <AppIcon name={f.app} hasIcon size={24} />
                <span className="truncate font-semibold text-foreground">{f.app}</span>
                <code className={CELL_MONO}>{sha7(f.sha)}</code>
              </Link>
              <span className={cn('text-ui', WIDE)}>{stepName(f.phase)}</span>
              <span className="min-w-0 text-muted-foreground text-ui @max-[46rem]/table:order-3 @max-[46rem]/table:col-span-2 @max-[46rem]/table:pl-9">
                <span
                  className="line-clamp-2 [overflow-wrap:anywhere]"
                  title={f.error ?? undefined}
                >
                  {f.error ?? 'It did not say why'}
                </span>
              </span>
              <span className={cn(CELL_QUIET, 'text-right')}>
                <Ago at={f.at} />
              </span>
            </li>
          ))}
        </ul>
        {more}
      </div>
    </Section>
  )
}
