import type { ReactNode } from 'react'
import { useCut } from '../../../components/cut'
import { Daily, Figure, TWO } from '../../../components/figure'
import { PageState } from '../../../components/parts'
import {
  CELL_QUIET,
  TABLE,
  TABLE_EMPTY,
  TABLE_HEAD,
  TABLE_LINK,
  TABLE_ROW,
  TABLE_ROW_LINK,
} from '../../../components/table'
import { BarList, Dot, Facts, Parts, Section } from '../../../components/viz'
import { cn } from '../../../lib/cn'
import { DASH, num } from '../../../lib/format'
import type { ActionsData } from '../data'
import { daily, osWord } from './shared'

// Server › Builds › Minutes: what GitHub's computers cost, and what your own would save.

type Minutes = Extract<ActionsData, { tab: 'minutes' }>

const min = (v: number): string => `${num(v)} min`

export function MinutesView({ d }: { d: Minutes }) {
  const t = d.totals
  const left = d.allowance - t.billedThisMonth
  const tight = t.billedThisMonth > d.allowance * 0.8
  const wall = t.raw.linux + t.raw.windows + t.raw.macos + t.raw.unknown
  const saved = d.saving.reduce((n, s) => n + s.billed, 0)
  return (
    <>
      <PageState>
        <span className="inline-flex items-center gap-2">
          <Dot state={left < 0 ? 'bad' : tight ? 'warn' : 'ok'} />
          {left < 0 ? `${min(-left)} over this month` : `${min(left)} left this month`}
        </span>
      </PageState>
      <div className="flex flex-col gap-11">
        <Section title={d.month.label} aside={`${num(d.allowance)} minutes are free`}>
          <div>
            <Parts
              total={d.allowance}
              parts={[{ label: 'Used', value: t.billedThisMonth, display: min(t.billedThisMonth) }]}
            />
            <p className="explain">
              {`Counted here as GitHub does it: each job in whole minutes, then Windows times ${num(d.multipliers.windows)} and macOS times ${num(d.multipliers.macos)}. Public projects are free and still counted, so this is the most it can be. GitHub's own count needs a key that is not on the home computer.`}
            </p>
          </div>
        </Section>
        <div className={TWO}>
          <Daily title="Minutes a day" days={daily(d.days)} show={min} empty="No minute was used" />
          <Figure title="What they went to" value={`${num(d.windowDays)} days`}>
            <BarList
              items={(['linux', 'windows', 'macos', 'unknown'] as const)
                .map((os) => ({
                  label: osWord(os),
                  value: t.billedByOs[os],
                  display: min(t.billedByOs[os]),
                }))
                .filter((i) => i.value > 0)
                .sort((a, b) => b.value - a.value)}
              empty="No minute was used"
            />
          </Figure>
        </div>
        <ByProject d={d} />
        <div className={TWO}>
          <Costly d={d} />
          <Section title="If they ran at home" aside={`${min(saved)} less`}>
            <div>
              <BarList
                items={[...d.saving]
                  .sort((a, b) => b.billed - a.billed)
                  .map((s) => ({
                    label: `${osWord(s.os)}, ${num(s.jobs)} jobs`,
                    value: s.billed,
                    display: min(s.billed),
                  }))}
                empty="Nothing ran at GitHub"
              />
              <p className="explain">
                Jobs one of your own computers could take. Runners is where you turn that on.
              </p>
            </div>
          </Section>
        </div>
        <Section title={`In ${num(d.windowDays)} days`}>
          <Facts
            list
            rows={[
              { k: 'Counted by GitHub', v: min(t.billed) },
              { k: 'As the clock ran', v: min(wall) },
              { k: 'Ran at home, for nothing', v: min(t.selfHosted) },
              { k: 'Jobs counted', v: num(t.jobs) },
              { k: 'Runs not looked into', v: num(t.unread) },
              { k: 'Projects read', v: num(t.readableRepos) },
            ]}
          />
        </Section>
      </div>
    </>
  )
}

const REPO_GRID = cn(
  'grid items-center gap-x-5',
  'grid-cols-[minmax(0,1fr)_5rem_5rem_5rem_5rem_5rem_6.5rem]',
  '@max-[46rem]/table:grid-cols-[minmax(0,1fr)_auto]',
)
const WIDE = '@max-[46rem]/table:hidden'

function Cell({ children }: { children: ReactNode }) {
  return <span className={cn(CELL_QUIET, 'text-right', WIDE)}>{children}</span>
}
const some = (n: number): string => (n === 0 ? DASH : num(n))

function ByProject({ d }: { d: Minutes }) {
  return (
    <Section title="By project" aside="Minutes">
      <div>
        <ul className={TABLE} aria-label="Minutes by project">
          <li className={cn(REPO_GRID, TABLE_HEAD, WIDE)}>
            <span>Project</span>
            <span className="text-right">Counted</span>
            <span className="text-right">Linux</span>
            <span className="text-right">Windows</span>
            <span className="text-right">macOS</span>
            <span className="text-right">At home</span>
            <span className="text-right">Not looked into</span>
          </li>
          {d.byRepo.length === 0 && <li className={TABLE_EMPTY}>No job was read.</li>}
          {d.byRepo.map((r) => (
            <li key={r.repo} className={cn(REPO_GRID, TABLE_ROW, TABLE_ROW_LINK)}>
              <span className="min-w-0">
                <a
                  href={`${r.url}/actions`}
                  target="_blank"
                  rel="noreferrer"
                  className={cn(TABLE_LINK, 'block truncate font-semibold text-foreground')}
                >
                  {r.repo}
                </a>
                <span className="hidden text-muted-foreground text-note @max-[46rem]/table:block">
                  {[
                    r.raw.linux > 0 && `Linux ${num(r.raw.linux)}`,
                    r.raw.windows > 0 && `Windows ${num(r.raw.windows)}`,
                    r.raw.macos > 0 && `macOS ${num(r.raw.macos)}`,
                    r.selfHosted > 0 && `at home ${num(r.selfHosted)}`,
                  ]
                    .filter(Boolean)
                    .join(', ')}
                </span>
              </span>
              <span className="text-right tabular-nums">{some(r.billed)}</span>
              <Cell>{some(r.raw.linux)}</Cell>
              <Cell>{some(r.raw.windows)}</Cell>
              <Cell>{some(r.raw.macos)}</Cell>
              <Cell>{some(r.selfHosted)}</Cell>
              <Cell>{r.unread === 0 ? DASH : `${num(r.unread)} runs`}</Cell>
            </li>
          ))}
        </ul>
        <p className="explain">
          The systems and "at home" are minutes as the clock ran. Only the newest 24 runs of a
          project are looked into.
        </p>
      </div>
    </Section>
  )
}

function Costly({ d }: { d: Minutes }) {
  const { shown, more } = useCut(d.byWorkflow, 6)
  return (
    <Section title="What costs most">
      <div>
        <ul className={TABLE} aria-label="Minutes by workflow">
          {d.byWorkflow.length === 0 && <li className={TABLE_EMPTY}>Nothing ran at GitHub.</li>}
          {shown.map((w) => {
            const [repo = '', ...name] = w.label.split(' · ')
            return (
              <li key={w.label} className={cn('flex items-center gap-4', TABLE_ROW)}>
                <span className="min-w-0 flex-1">
                  <span className="block truncate font-semibold">{`${repo}, ${name.join(' · ')}`}</span>
                  {w.topJob !== null && (
                    <span className="block text-muted-foreground text-note [overflow-wrap:anywhere]">
                      {`Most of it: ${w.topJob}, ${min(w.topJobBilled)}`}
                    </span>
                  )}
                </span>
                <span className="flex-none tabular-nums">{min(w.billed)}</span>
              </li>
            )
          })}
        </ul>
        {more}
      </div>
    </Section>
  )
}
