import { useState } from 'react'
import { Ago } from '../../../components/ago'
import { Find, useCut } from '../../../components/cut'
import { THREE } from '../../../components/figure'
import { OutIcon } from '../../../components/out-icon'
import { PageState, SidePanel } from '../../../components/parts'
import {
  CELL_QUIET,
  TABLE,
  TABLE_EMPTY,
  TABLE_HEAD,
  TABLE_LINK,
  TABLE_ROW,
  TABLE_ROW_LINK,
} from '../../../components/table'
import { MONO } from '../../../components/tokens'
import { Button } from '../../../components/ui/button'
import { BarList, Dot, Facts, Section } from '../../../components/viz'
import { cn } from '../../../lib/cn'
import { DASH, num } from '../../../lib/format'
import type { ActionsData } from '../data'
import { placesOf, systemOf } from '../data/parse'
import { startedBy } from './runs'
import { accessWord, Ended, Out, took } from './shared'

// Server › Builds › Workflows: everything GitHub can run for your projects.

type Workflows = Extract<ActionsData, { tab: 'workflows' }>
type Repo = Workflows['repos'][number]
type Workflow = Repo['workflows'][number] & { repo: string }

const WF_GRID = cn(
  'grid items-center gap-x-6 @max-[60rem]/table:gap-x-4',
  'grid-cols-[minmax(0,1.4fr)_minmax(0,6.75rem)_minmax(0,1.6fr)_minmax(0,1.2fr)_5.75rem_5.5rem]',
  '@max-[46rem]/table:grid-cols-[minmax(0,1fr)_auto] @max-[46rem]/table:gap-y-0.5',
)
const WIDE = '@max-[46rem]/table:hidden'

/** A label as the file writes it, without the remark beside it. */
const bare = (label: string): string => label.split('#')[0]?.trim() ?? label
const asks = (w: Workflow): string => {
  const labels = w.runsOn.map(bare)
  const at = placesOf(labels)
  if (at.length > 0) return at.join(', ')
  const named = [...new Set(labels.map((l) => systemOf(l) ?? l))]
  return named.length === 0 ? DASH : named.join(', ')
}
const inWords = (l: string[]): string =>
  l.map((s, i) => (i === 0 ? s : s.charAt(0).toLowerCase() + s.slice(1))).join(', ')
const starts = (w: Workflow): string =>
  w.triggers.length === 0 ? DASH : inWords(w.triggers.map(startedBy))

const seen = (r: Repo) => r.access.files === 'app' || r.access.files === 'public'

export function WorkflowsView({ d }: { d: Workflows }) {
  const [q, setQ] = useState('')
  const [open, setOpen] = useState<string | null>(null)
  const t = d.totals
  const all = d.repos.flatMap((r) => r.workflows.map((w) => ({ ...w, repo: r.repo })))
  const broken = (w: Workflow) =>
    ['failure', 'timed_out', 'startup_failure'].includes(w.lastRun?.conclusion ?? '')
  const list = [...all].sort(
    (a, b) =>
      Number(broken(b)) - Number(broken(a)) ||
      (b.lastRun?.at ?? '').localeCompare(a.lastRun?.at ?? ''),
  )
  const like = q.trim().toLowerCase()
  const found = list.filter((w) => `${w.name} ${w.repo} ${w.path}`.toLowerCase().includes(like))
  const { shown, more } = useCut(found, 12, like !== '')
  const uses = useCut(t.actions, 6)
  const at = shown.findIndex((w) => w.id === open)
  const one = shown[at]
  const failing = all.filter(broken).length
  const none = d.repos.filter((r) => r.workflows.length === 0 && seen(r))
  const unread = d.repos.filter((r) => !seen(r))
  return (
    <>
      <PageState>
        <span className="inline-flex items-center gap-2">
          <Dot state={failing > 0 ? 'warn' : 'ok'} />
          {failing > 0
            ? `${num(failing)} of ${num(t.workflows)} failed last time`
            : `${num(t.workflows)}, each passed last time`}
        </span>
      </PageState>
      <div className="flex flex-col gap-11">
        <Section
          title="What can run"
          aside={<Find value={q} onChange={setQ} label="Find a workflow" />}
        >
          <div>
            <ul className={TABLE} aria-label="Workflows">
              <li className={cn(WF_GRID, TABLE_HEAD, WIDE)}>
                <span>Name</span>
                <span>Project</span>
                <span>Starts with</span>
                <span>Asks for</span>
                <span>Last time</span>
                <span className="text-right">When</span>
              </li>
              {shown.length === 0 && (
                <li className={TABLE_EMPTY}>
                  {like === '' ? 'No project has anything to run.' : 'Nothing is called that.'}
                </li>
              )}
              {shown.map((w) => (
                <li key={w.id} className={cn(WF_GRID, TABLE_ROW, TABLE_ROW_LINK)}>
                  <button
                    type="button"
                    aria-pressed={open === w.id}
                    onClick={() => setOpen(open === w.id ? null : w.id)}
                    className={cn(
                      TABLE_LINK,
                      'min-w-0 cursor-pointer border-0 bg-transparent p-0 text-left font-semibold text-foreground',
                    )}
                  >
                    {w.name}
                  </button>
                  <span className={cn(CELL_QUIET, 'truncate @max-[46rem]/table:order-3')}>
                    {w.repo}
                  </span>
                  <span className={cn(CELL_QUIET, WIDE)}>{starts(w)}</span>
                  <span className={cn(CELL_QUIET, WIDE)}>{asks(w)}</span>
                  <span className="@max-[46rem]/table:order-2 @max-[46rem]/table:text-right">
                    <Last w={w} />
                  </span>
                  <span className={cn(CELL_QUIET, 'text-right @max-[46rem]/table:order-4')}>
                    {w.lastRun === null ? DASH : <Ago at={w.lastRun.at} />}
                  </span>
                </li>
              ))}
            </ul>
            {more}
            {none.length > 0 && (
              <p className="m-0 mt-3 text-muted-foreground text-note">
                {`Nothing to run in ${none.map((r) => r.repo).join(', ')}.`}
              </p>
            )}
          </div>
        </Section>
        {unread.length > 0 && (
          <Section title="Could not be read" aside={num(unread.length)}>
            <Facts list rows={unread.map((r) => ({ k: r.repo, v: accessWord(r.access.files) }))} />
          </Section>
        )}
        <div className={THREE}>
          <Section title="What starts them">
            <BarList
              items={[
                { label: 'By hand', value: t.dispatchable },
                { label: 'A push', value: t.onPush },
                { label: 'A pull request', value: t.onPullRequest },
                { label: 'The clock', value: t.scheduled },
              ]
                .filter((i) => i.value > 0)
                .sort((a, b) => b.value - a.value)}
              empty="Nothing"
            />
          </Section>
          <Section title="What they ask for" aside="Jobs">
            <BarList
              items={[
                { label: 'Linux', value: t.images.linux },
                { label: 'Windows', value: t.images.windows },
                { label: 'macOS', value: t.images.macos },
                { label: 'Your own computers', value: t.selfHosted },
                { label: 'Not named in the file', value: t.images.unknown },
              ]
                .filter((i) => i.value > 0)
                .sort((a, b) => b.value - a.value)}
              empty="Nothing"
            />
          </Section>
          <Section title="What they use">
            <div>
              <BarList items={uses.shown} empty="Nothing of others" />
              {uses.more}
              <p className="explain">
                Code of others that runs inside each one, and in how many it is used.
              </p>
            </div>
          </Section>
        </div>
      </div>
      {one !== undefined && (
        <Panel
          w={one}
          onClose={() => setOpen(null)}
          onStep={(by) => setOpen(shown[at + by]?.id ?? open)}
        />
      )}
    </>
  )
}

function Last({ w }: { w: Workflow }) {
  if (w.lastRun !== null)
    return <Ended status={w.lastRun.status} conclusion={w.lastRun.conclusion} />
  return (
    <span className="text-muted-foreground">
      {w.state === 'active' || w.state === 'unknown' ? 'Not lately' : 'Turned off'}
    </span>
  )
}

function Panel({
  w,
  onClose,
  onStep,
}: {
  w: Workflow
  onClose: () => void
  onStep: (by: 1 | -1) => void
}) {
  return (
    <SidePanel
      title={w.name}
      state={w.repo}
      onClose={onClose}
      onStep={onStep}
      actions={
        <>
          {w.lastRun !== null && (
            <Button asChild>
              <a href={w.lastRun.url} target="_blank" rel="noreferrer">
                Open the last run <OutIcon />
              </a>
            </Button>
          )}
          <Button asChild variant="outline">
            <a href={w.url} target="_blank" rel="noreferrer">
              Open the file <OutIcon />
            </a>
          </Button>
        </>
      }
    >
      <Facts
        list
        rows={[
          { k: 'Last time', v: <Last w={w} /> },
          { k: 'When', v: w.lastRun === null ? DASH : <Ago at={w.lastRun.at} /> },
          { k: 'Runs, 30 days', v: num(w.runs) },
          { k: 'Failed', v: num(w.failed) },
          { k: 'Usually takes', v: took(w.p50) },
          { k: 'Starts with', v: starts(w) },
          ...(w.schedules.length === 0 ? [] : [{ k: 'At', v: w.schedules.join(', ') }]),
          { k: 'Jobs', v: num(w.jobs) },
          {
            k: 'Asks for',
            v: <span className={MONO}>{[...new Set(w.runsOn.map(bare))].join(', ') || DASH}</span>,
          },
          { k: 'File', v: <span className={MONO}>{w.path.split('/').at(-1)}</span> },
        ]}
      />
      {w.uses.length > 0 && (
        <Section title="Uses" aside={num(w.uses.length)}>
          <ul className="m-0 flex list-none flex-col gap-2 p-0 text-ui">
            {w.uses.map((u) => (
              <li key={u} className="[overflow-wrap:anywhere]">
                <Out href={`https://github.com/${u.split('/').slice(0, 2).join('/')}`}>{u}</Out>
              </li>
            ))}
          </ul>
        </Section>
      )}
    </SidePanel>
  )
}
