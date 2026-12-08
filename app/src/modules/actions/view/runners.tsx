import {
  CELL_MONO,
  CELL_NAME,
  CELL_QUIET,
  TABLE,
  TABLE_HEAD,
  TABLE_ROW,
} from '../../../components/table'
import { TableSection } from '../../../components/table-section'
import {
  CAPTION,
  FOOT,
  LIST,
  MONO,
  NOTE,
  ROW,
  ROW_MAIN,
  ROW_SIDE,
} from '../../../components/tokens'
import { Board, BoardGrid, Pulse, Stat, StatStrip } from '../../../components/viz'
import { cn } from '../../../lib/cn'
import { num, since } from '../../../lib/format'
import { LINK_UNKNOWN } from '../../../lib/node-link'
import type { ActionsData } from '../data'
import {
  QueueBoard,
  RunHereBoard,
  RunnerMachinesBoard,
  RunsBoard,
  SetupBoard,
} from './runners-here'
import { accessWord, Ext, osWord } from './shared'

type Runners = Extract<ActionsData, { tab: 'runners' }>

export function RunnersView({ d }: { d: Runners }) {
  const f = runnersFacts({ d })
  const { online, unknown, going, demandTotal, minutesTotal } = f

  return (
    <>
      <StatStrip>
        <Stat
          label="Machines on the network"
          value={num(d.machines.length)}
          sub={`${num(online)} online${unknown > 0 ? ` · ${num(unknown)} unknown` : ''}`}
        />
        <Stat
          label={`Hosted jobs · 30 days`}
          value={num(demandTotal)}
          sub={`${num(minutesTotal)} wall minutes`}
        />
        {d.demand.map((x) => (
          <Stat
            key={x.os}
            label={`Ask for ${osWord(x.os)}`}
            value={num(x.jobs)}
            sub={`${num(x.workflows)} in files`}
          />
        ))}
        <Stat
          label="Run here · 30 days"
          value={num(d.here.month.jobs)}
          sub={`${num(d.here.month.minutes)} minutes`}
        />
        <Stat
          label="Waiting for a runner"
          value={num(d.here.queue.length)}
          sub={`${num(going)} going`}
        />
      </StatStrip>

      <BoardGrid>
        <SetupBoard here={d.here} />

        <RunnerMachinesBoard here={d.here} />

        <QueueBoard here={d.here} />

        <RunsBoard here={d.here} />

        <RunHereBoard here={d.here} />

        <RegisteredWithGitHubBoard f={f} />

        <MachinesThatCouldTakeAJobTable f={f} />

        <HowARunnerHereWorksBoard />
      </BoardGrid>
    </>
  )
}

/** What the page's boards read. */
function runnersFacts({ d }: { d: Runners }) {
  const online = d.machines.filter((m) => m.online === true).length
  const unknown = d.machines.filter((m) => m.online === null).length
  const registered = d.registered.flatMap((r) => r.runners)
  const demandTotal = d.demand.reduce((s, x) => s + x.jobs, 0)
  const minutesTotal = d.demand.reduce((s, x) => s + x.minutes, 0)
  const going = d.here.runs.filter((r) => r.state !== 'ended').length
  return { d, online, unknown, registered, going, demandTotal, minutesTotal }
}

type RunnersFacts = NonNullable<ReturnType<typeof runnersFacts>>

/** Machine · platform · labels · demand · state. Labels and platform step away first. */
const MACHINE_GRID =
  'grid items-center gap-x-6 px-5 grid-cols-[minmax(9rem,1fr)_minmax(9rem,1fr)_minmax(9rem,1fr)_minmax(9rem,0.9fr)_8rem] @max-[52rem]/table:grid-cols-[minmax(9rem,1fr)_minmax(8rem,0.9fr)_7rem] @max-[52rem]/table:[&>.side]:hidden @max-[38rem]/table:grid-cols-[minmax(0,1fr)_auto] @max-[38rem]/table:gap-x-3 @max-[38rem]/table:[&>.ask]:hidden'

function MachinesThatCouldTakeAJobTable({ f }: { f: RunnersFacts }) {
  const { d } = f
  return (
    <TableSection title="What the hosted jobs ask for" aside="this box and every approved node">
      <ul className={TABLE} aria-label="Machines that could run a job">
        <li className={cn(MACHINE_GRID, TABLE_HEAD)}>
          <span>Machine</span>
          <span className="side">Platform</span>
          <span className="side">Would answer to</span>
          <span className="ask">Asked for, a month</span>
          <span className="text-right">State</span>
        </li>
        {d.machines.map((m) => (
          <li key={m.id} className={cn(MACHINE_GRID, TABLE_ROW)}>
            <span className="flex min-w-0 flex-col">
              <span className={cn(CELL_NAME, '@max-[38rem]/table:whitespace-normal')}>
                {m.name}
              </span>
              {/* On a phone platform, demand and labels are this second line. */}
              <span className="hidden text-[0.75rem] text-muted-foreground @max-[38rem]/table:block">
                {osWord(m.os)} · {m.arch}
                {m.agentVersion !== null && ` · agent ${m.agentVersion}`}
                {' · '}
                {m.demand === 0
                  ? 'no job asked for this OS'
                  : `${num(m.demand)} jobs · ${num(m.minutes)} min a month`}
                {' · '}
                {m.labels.join(', ')}
              </span>
            </span>
            <span className={cn(CELL_QUIET, 'side truncate')}>
              {osWord(m.os)} · {m.arch}
              {m.agentVersion !== null && ` · agent ${m.agentVersion}`}
            </span>
            {/* The same labels on every row, so they recede to one quiet line
                rather than a chip each. */}
            <span className={cn(CELL_MONO, 'side')} title={m.labels.join(', ')}>
              {m.labels.join(', ')}
            </span>
            <span className={cn(CELL_QUIET, 'ask', m.demand > 0 && 'text-subdued')}>
              {m.demand === 0
                ? 'no job asked for this OS'
                : `${num(m.demand)} jobs · ${num(m.minutes)} min`}
            </span>
            {/* Online is the norm; only a machine that has gone quiet, or
                cannot be read, gets a mark. */}
            <span className="flex items-center justify-end gap-2 text-right text-[0.78rem]">
              {m.box ? (
                <span className="text-muted-foreground">the control plane</span>
              ) : m.online === true ? (
                <span className="text-muted-foreground">online</span>
              ) : m.online === null ? (
                <span className="text-muted-foreground">{LINK_UNKNOWN}</span>
              ) : (
                <>
                  <Pulse on={false} tone="muted" />
                  <span className="text-warning">last heard {since(m.lastSeenAgo)}</span>
                </>
              )}
            </span>
          </li>
        ))}
      </ul>
      <p className={FOOT}>
        A job picks its runner by labels. A Mac switched on in Settings takes the jobs that ask for
        its labels. Linux and Windows runners are not built yet.
      </p>
    </TableSection>
  )
}

function RegisteredWithGitHubBoard({ f }: { f: RunnersFacts }) {
  const { d, registered } = f
  return (
    <Board
      title="Registered with GitHub"
      icon="panels"
      span={6}
      aside={d.canListRunners ? <span className={NOTE}>read</span> : undefined}
    >
      {d.canListRunners ? (
        registered.length === 0 ? (
          <p className={CAPTION}>No self-hosted runner is registered on any watched repository.</p>
        ) : (
          <ul className={LIST}>
            {registered.map((r) => (
              <li key={r.name} className={ROW}>
                <Pulse
                  on={r.status === 'online'}
                  tone={r.busy ? 'accent' : r.status === 'online' ? 'ok' : 'muted'}
                />
                <span className={ROW_MAIN}>{r.name}</span>
                <span className={ROW_SIDE}>
                  {r.os} · {r.busy ? 'busy' : r.status}
                </span>
              </li>
            ))}
          </ul>
        )
      ) : (
        <p className="m-0 text-[0.8rem] leading-[1.5]">
          The token this page reads GitHub with may not list a repository's runners. The runners
          this box starts are listed above, and each removes itself from GitHub after its job.
        </p>
      )}
      {d.canListRunners && (
        <p className={CAPTION}>
          {d.registered
            .slice(0, 4)
            .map((r) => `${r.repo}: ${accessWord(r.access)}`)
            .join(' · ')}
        </p>
      )}
    </Board>
  )
}

function HowARunnerHereWorksBoard() {
  return (
    <Board title="How a runner here works" icon="logs" span={12}>
      <ul className="m-0 grid list-none gap-x-6 gap-y-3 p-0 text-[0.8rem] leading-[1.55] text-muted-foreground sm:grid-cols-2 [&_b]:text-foreground">
        <li>
          <b className="[font-weight:560]">Per job, then gone.</b> GitHub tells the box when a job
          that asks for <span className={MONO}>self-hosted</span> is queued. The box registers a
          one-job runner on that repository and hands it to a machine with matching labels. The
          runner takes one job and removes itself.
        </li>
        <li>
          <b className="[font-weight:560]">Through the agent.</b> The machine's agent downloads
          GitHub's runner, checks its digest, and runs it as the logged-in account, so a job sees
          the Xcode and Homebrew that account has. The box moves every machine to the newest runner
          release by itself.
        </li>
        <li>
          <b className="[font-weight:560]">Never a pull request.</b> A job runs with the account's
          own rights on that machine. Only a run started by a push, by hand, on a schedule or by a
          release gets a runner, and never one whose code comes from a fork. While any other job of
          a repository waits, no runner starts for that repository.
        </li>
        <li>
          <b className="[font-weight:560]">One token per runner.</b> Registering a runner needs{' '}
          <span className={MONO}>administration: write</span>. Only root on the box mints a token
          with it, for one repository, and revokes it in the same step.
        </li>
      </ul>
      <p className={FOOT}>
        <Ext
          href="https://docs.github.com/en/actions/hosting-your-own-runners"
          className="text-primary"
        >
          GitHub's self-hosted runner docs
        </Ext>{' '}
        explain labels and just-in-time runners.
      </p>
    </Board>
  )
}
