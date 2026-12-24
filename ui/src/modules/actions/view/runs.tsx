import { Daily, TWO } from '../../../components/figure'
import { PageState } from '../../../components/parts'
import { BarList, Dot, Facts, Section } from '../../../components/viz'
import { cn } from '../../../lib/cn'
import { num, pct } from '../../../lib/format'
import type { ActionsData } from '../data'
import { Lately, Tally } from './runs-tables'
import { daily, NotRead, took } from './shared'

// Server › Builds › GitHub runs: what GitHub does with your projects.

export type Runs = Extract<ActionsData, { tab: 'runs' }>

const STARTED: Record<string, string> = {
  push: 'A push',
  pull_request: 'A pull request',
  workflow_run: 'Another run',
  workflow_dispatch: 'By hand',
  schedule: 'The clock',
  release: 'A release',
  dynamic: 'GitHub itself',
}
export const startedBy = (event: string): string => STARTED[event] ?? event.replace(/_/g, ' ')

export function RunsView({ d }: { d: Runs }) {
  const t = d.totals
  const ended = t.ok + t.failed
  // Red only while the newest thing that ended is a failure: an old one is history.
  const last = d.recent.find((r) => r.status === 'completed')
  const bad = last !== undefined && d.failures.some((f) => f.id === last.id)
  return (
    <>
      <PageState>
        <span className="inline-flex items-center gap-2">
          <Dot state={t.running > 0 ? 'run' : bad ? 'bad' : 'ok'} />
          {t.running > 0
            ? `${num(t.running)} running now`
            : t.runs === 0
              ? 'Nothing ran lately'
              : bad
                ? `The last one failed, in ${last.repo}`
                : 'The last one passed'}
        </span>
      </PageState>
      <div className="flex flex-col gap-11">
        <Lately d={d} />
        <NotRead unreadable={d.unreadable} publicRepos={d.publicRepos} budget={d.budget} />
        <div className={TWO}>
          <Daily title="Runs a day" days={daily(d.days)} empty="Nothing ran in this time" />
          <Section title="What started them">
            <BarList
              items={d.byEvent.map((e) => ({ label: startedBy(e.label), value: e.value }))}
              empty="Nothing ran"
            />
          </Section>
        </div>
        <Section title={`In ${num(d.windowDays)} days`}>
          <div className={PAIR}>
            <Facts
              list
              rows={[
                { k: 'Runs', v: num(t.runs) },
                {
                  k: 'Passed',
                  v: ended === 0 ? '0' : `${num(t.ok)}, ${pct((100 * t.ok) / ended)}`,
                },
                { k: 'Failed', v: num(t.failed) },
                { k: 'Stopped', v: num(t.cancelled) },
              ]}
            />
            <Facts
              list
              rows={[
                { k: 'Usually takes', v: took(t.p50) },
                { k: 'Nearly always within', v: took(t.p95) },
                { k: 'Waiting now', v: num(t.queued) },
                { k: 'Projects read', v: `${num(t.readable)} of ${num(t.watched)}` },
              ]}
            />
          </div>
        </Section>
        <div className={TWO}>
          <Tally
            title="By project"
            rows={d.byRepo
              .filter((r) => r.runs > 0)
              .map((r) => ({
                ...r,
                name: r.repo,
                note: r.total > r.runs ? `The last ${num(r.runs)} of ${num(r.total)}` : undefined,
                url: `${r.url}/actions`,
              }))}
            quiet={d.byRepo.filter((r) => r.runs === 0 && r.access === 'app').map((r) => r.repo)}
          />
          <Tally
            title="By workflow"
            rows={d.byWorkflow.map((w) => {
              const [repo = '', ...name] = w.label.split(' · ')
              return {
                ...w,
                name: name.join(' · ') || repo,
                note: name.length > 0 ? repo : undefined,
              }
            })}
          />
        </div>
      </div>
    </>
  )
}

const PAIR = cn(
  'grid grid-cols-2 gap-x-12',
  '@max-[52rem]/page:grid-cols-1 @max-[52rem]/page:[&>*+*]:border-border @max-[52rem]/page:[&>*+*]:border-t',
)
