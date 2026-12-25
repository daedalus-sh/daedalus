import { Link } from '@tanstack/react-router'
import { Laptop, type LucideIcon, Monitor, Server } from 'lucide-react'
import { Ago } from '../../../components/ago'
import { TWO } from '../../../components/figure'
import { Face, Row, Rows } from '../../../components/home/rows'
import { PageState } from '../../../components/parts'
import { CELL_QUIET, TABLE, TABLE_HEAD, TABLE_ROW } from '../../../components/table'
import { MONO } from '../../../components/tokens'
import { Dot, Facts, Section } from '../../../components/viz'
import { called } from '../../../lib/agent/updates'
import { cn } from '../../../lib/cn'
import { num, since } from '../../../lib/format'
import type { ActionsData } from '../data'
import { DoneHere, Waiting } from './runners-here'
import { accessWord, Out, osWord } from './shared'

// Server › Builds › Runners: your own computers doing GitHub's jobs.

type Runners = Extract<ActionsData, { tab: 'runners' }>
type Machine = Runners['machines'][number]
type Taker = Runners['here']['machines'][number]

const FACE: Record<string, LucideIcon> = { macos: Laptop, windows: Monitor, linux: Server }

/** What a computer that takes jobs says of itself. */
function ready(t: Taker): { state: 'ok' | 'off' | 'warn' | 'run'; word: string } {
  if (t.connected === null) return { state: 'off', word: 'Not known now' }
  if (!t.connected) return { state: 'off', word: 'Not connected' }
  if (t.report === null) return { state: 'off', word: 'Has not said yet' }
  if (t.report.blocked !== null) return { state: 'warn', word: t.report.blocked }
  if (t.report.release === 'failed') return { state: 'warn', word: t.report.release_message }
  if (t.report.release === 'downloading') return { state: 'run', word: 'Gets ready' }
  return { state: 'ok', word: 'Ready' }
}

export function RunnersView({ d }: { d: Runners }) {
  const { here } = d
  const going = here.runs.filter((r) => r.state !== 'ended')
  const able = here.machines.filter((m) => ready(m).state === 'ok').length
  return (
    <>
      <PageState>
        <span className="inline-flex items-center gap-2">
          <Dot
            state={
              going.length > 0
                ? 'run'
                : here.queue.some((q) => q.held !== null)
                  ? 'warn'
                  : able > 0
                    ? 'ok'
                    : 'off'
            }
          />
          {going.length > 0
            ? `${num(going.length)} at work${here.queue.length > 0 ? `, ${num(here.queue.length)} waiting` : ''}`
            : here.queue.length > 0
              ? `${num(here.queue.length)} waiting`
              : able > 0
                ? `${num(able)} ready`
                : 'None is turned on'}
        </span>
      </PageState>
      <div className="flex flex-col gap-11">
        <Computers d={d} />
        <Waiting here={here} />
        <DoneHere here={here} />
        <StillThere d={d} />
        <div className={TWO}>
          <HowToAsk d={d} />
          <Known d={d} />
        </div>
      </div>
    </>
  )
}

function Computers({ d }: { d: Runners }) {
  const { here } = d
  return (
    <Section
      title="Your computers"
      aside={
        <Link
          to="/computers/roles"
          className="relative font-medium text-muted-foreground no-underline before:absolute before:-inset-x-2 before:-inset-y-3 hover:text-foreground hover:no-underline"
        >
          Turn on or off
        </Link>
      }
    >
      {!here.configured && (
        <p className="m-0 text-muted-foreground text-ui">
          Daedalus is not connected to GitHub yet. Connect it in{' '}
          <Link to="/settings" search={{ tab: 'accounts' }} className="text-foreground">
            Settings, Accounts
          </Link>
          .
        </p>
      )}
      <Rows label="Your computers">
        {d.machines.map((m) => {
          const t = here.machines.find((x) => x.id === m.id)
          const now = t === undefined ? null : ready(t)
          return (
            <Row
              key={m.id}
              face={<Face icon={FACE[m.os] ?? Monitor} />}
              name={t?.name ?? m.name}
              what={
                t === undefined
                  ? osWord(m.os)
                  : [
                      osWord(m.os),
                      t.parallel === 1 ? 'one at a time' : `${num(t.parallel)} at a time`,
                      t.report?.user == null ? null : `as ${t.report.user}`,
                      t.report?.version == null
                        ? null
                        : `runner ${t.report.version.replace(/^v/, '')}`,
                    ]
                      .filter((x) => x !== null)
                      .join(', ')
              }
              value={
                <>
                  <Dot state={now?.state ?? 'off'} />
                  {now?.word ?? cannot(m)}
                </>
              }
            />
          )
        })}
      </Rows>
      {here.pass.notes.map((n) => (
        <p key={n} className="m-0 text-ui">
          {n}
        </p>
      ))}
      <p className="explain">
        GitHub tells Daedalus when a job waits for one of your computers. The computer gets a runner
        for that one job, and it is gone after it. It runs as the person signed in there, so it sees
        what they installed. A pull request and code from a copy of the project never get one.
        {here.pass.at !== null && (
          <>
            {' '}
            Daedalus looked for jobs that wait <Ago at={here.pass.at} />.
          </>
        )}
      </p>
    </Section>
  )
}

const archWord = (m: Machine): string =>
  m.os === 'macos' && /^(arm64|aarch64)$/i.test(m.arch) ? 'Apple silicon' : m.arch

/** Only a Mac can take jobs so far. */
const cannot = (m: Machine): string => (m.os === 'macos' ? 'Turned off' : 'Not possible yet')

const OS_GRID = cn(
  'grid items-center gap-x-6',
  'grid-cols-[minmax(0,10rem)_5rem_6rem_6rem_minmax(0,1fr)]',
  '@max-[40rem]/table:grid-cols-[minmax(0,1fr)_auto] @max-[40rem]/table:gap-y-0.5',
)
const WIDE = '@max-[40rem]/table:hidden'

function StillThere({ d }: { d: Runners }) {
  const jobs = d.demand.reduce((n, x) => n + x.jobs, 0)
  const minutes = d.demand.reduce((n, x) => n + x.minutes, 0)
  return (
    <Section
      title="What GitHub still runs for you"
      aside={`${num(jobs)} jobs, ${num(minutes)} min in 30 days`}
    >
      <ul className={TABLE} aria-label="Jobs at GitHub by system">
        <li className={cn(OS_GRID, TABLE_HEAD, WIDE)}>
          <span>They ask for</span>
          <span className="text-right">Jobs</span>
          <span className="text-right">Minutes</span>
          <span className="text-right">Workflows</span>
          <span>Could run on</span>
        </li>
        {d.demand.map((x) => {
          const could = d.machines.filter((m) => m.os === x.os)
          return (
            <li key={x.os} className={cn(OS_GRID, TABLE_ROW)}>
              <span className="font-semibold">{osWord(x.os)}</span>
              <span className={cn(CELL_QUIET, 'text-right', WIDE)}>{num(x.jobs)}</span>
              <span className={cn(CELL_QUIET, 'text-right', WIDE)}>{num(x.minutes)}</span>
              <span className={cn(CELL_QUIET, 'text-right', WIDE)}>{num(x.workflows)}</span>
              <span className="hidden text-right text-muted-foreground tabular-nums @max-[40rem]/table:block">
                {`${num(x.jobs)} jobs, ${num(x.minutes)} min`}
              </span>
              <span className="min-w-0 text-muted-foreground @max-[40rem]/table:col-span-2">
                {could.length === 0
                  ? 'None of yours'
                  : could
                      .map((m) =>
                        m.online === false && m.lastSeenAgo !== null
                          ? `${m.name}, last seen ${since(m.lastSeenAgo)}`
                          : m.name,
                      )
                      .join(', ')}
              </span>
            </li>
          )
        })}
      </ul>
    </Section>
  )
}

function HowToAsk({ d }: { d: Runners }) {
  return (
    <Section title="What a job asks with">
      <Facts
        list
        rows={d.machines.map((m) => ({
          k: m.name,
          v: (
            <>
              <span className={cn(MONO, 'block')}>{m.labels.join(', ')}</span>
              <span className="block text-muted-foreground text-note">
                {`${archWord(m)}${m.agentVersion === null ? '' : `, Daedalus ${called(m.agentVersion)}`}`}
              </span>
            </>
          ),
        }))}
      />
      <p className="m-0 text-muted-foreground text-ui">
        In the file: <span className={MONO}>runs-on: [self-hosted, macOS, ARM64]</span>.{' '}
        <Out href="https://docs.github.com/en/actions/hosting-your-own-runners">
          GitHub on runners
        </Out>
      </p>
    </Section>
  )
}

function Known({ d }: { d: Runners }) {
  const known = d.registered.flatMap((r) => r.runners.map((x) => ({ ...x, repo: r.repo })))
  return (
    <Section title="Known to GitHub">
      {known.length > 0 ? (
        <Facts
          list
          rows={known.map((r) => ({
            k: `${r.name}, for ${r.repo}`,
            v: r.busy ? 'At work' : r.status === 'online' ? 'Ready' : 'Not there',
          }))}
        />
      ) : (
        <p className="m-0 text-muted-foreground text-ui">
          {d.canListRunners
            ? 'None now. One is there only while it does its job.'
            : 'GitHub does not let Daedalus see this list. Each runner takes itself off it after its job.'}
        </p>
      )}
      <details className="mt-2 text-ui">
        <summary className="flex min-h-9 cursor-pointer items-center text-muted-foreground max-rail:min-h-11 hover:text-foreground">
          {`${num(d.registered.length)} projects asked`}
        </summary>
        <Facts list rows={d.registered.map((r) => ({ k: r.repo, v: accessWord(r.access) }))} />
      </details>
    </Section>
  )
}
