import { Link } from '@tanstack/react-router'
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
import { Board, Chip, Pulse } from '../../../components/viz'
import { cn } from '../../../lib/cn'
import { ago, duration, num, since } from '../../../lib/format'
import { LINK_UNKNOWN } from '../../../lib/node-link'
import type { RunnersHere } from '../data/runners'
import { Ext, SampleRows } from './shared'

// The runners this box starts on its machines (core/runners/): what is
// missing before one can start, the machines, the queue, the runs.

/** The step that is missing, when one is. Nothing when runners can start. */
export function SetupBoard({ here }: { here: RunnersHere }) {
  const settings = (label: string, tab: 'integrations' | 'machines') => (
    <Link to="/settings" search={{ tab }} className="text-primary">
      {label}
    </Link>
  )
  if (here.app === null) {
    return (
      <Board title="Set up runners" icon="panels" span={12} aside={<Chip tone="warn">no App</Chip>}>
        <p className="m-0 text-[0.8rem] leading-[1.5]">
          Runners need their own GitHub App. It may register a runner on the repositories you
          install it on, and nothing else. Create it in{' '}
          {settings('Settings › Integrations', 'integrations')}.
        </p>
      </Board>
    )
  }
  if (!here.configured) {
    return (
      <Board title="Set up runners" icon="panels" span={12} aside={<Chip tone="warn">apply</Chip>}>
        <p className="m-0 text-[0.8rem] leading-[1.5]">
          The runners App <span className={MONO}>{here.app.slug}</span> exists, but the running
          system does not hold its key yet. Apply the pending change.
        </p>
      </Board>
    )
  }
  if (here.machines.length === 0) {
    return (
      <Board title="Set up runners" icon="panels" span={12} aside={<Chip>no machine</Chip>}>
        <p className="m-0 text-[0.8rem] leading-[1.5]">
          No machine runs runners. Switch one on in {settings('Settings › Machines', 'machines')},
          and install the App on the repositories that may use it:{' '}
          <Ext href={here.app.installUrl} className="text-primary">
            {here.app.slug}
          </Ext>
          .
        </p>
      </Board>
    )
  }
  return null
}

export function RunnerMachinesBoard({ here }: { here: RunnersHere }) {
  if (here.machines.length === 0) return null
  return (
    <Board
      title="Machines that run runners"
      icon="panels"
      span={12}
      aside={
        here.app === null ? undefined : (
          <Ext href={here.app.installUrl} className={NOTE}>
            repositories
          </Ext>
        )
      }
    >
      <ul className={LIST}>
        {here.machines.map((m) => {
          const r = m.report
          const state =
            m.connected === null
              ? LINK_UNKNOWN
              : !m.connected
                ? 'not connected'
                : r === null
                  ? 'has not reported yet'
                  : (r.blocked ?? 'ready')
          const ready = m.connected === true && r !== null && r.blocked === null
          return (
            <li key={m.id} className={ROW}>
              <Pulse on={ready} tone={ready ? 'ok' : 'muted'} />
              <span className={ROW_MAIN}>
                <b className="[font-weight:560]">{m.name}</b>
                <span className={cn(MONO, 'ml-2 text-muted-foreground')}>
                  {m.labels.join(', ')}
                </span>
              </span>
              <span className={cn(ROW_SIDE, !ready && m.connected !== null && 'text-warning')}>
                {state}
                {r !== null && r.version !== null && ` · runner ${r.version}`}
                {r !== null && r.release === 'downloading' && ' · downloading'}
                {r !== null && r.release === 'failed' && ` · ${r.release_message}`}
                {r !== null && r.user !== null && ` · as ${r.user}`}
                {` · ${String(m.parallel)} at once`}
              </span>
            </li>
          )
        })}
      </ul>
      {here.pass.notes.length > 0 && (
        <ul className="m-0 mt-3 flex list-none flex-col gap-1 p-0 text-[0.78rem] text-warning">
          {here.pass.notes.map((n) => (
            <li key={n}>{n}</li>
          ))}
        </ul>
      )}
      <p className={FOOT}>
        A job asks for a machine with{' '}
        <span className={MONO}>runs-on: [self-hosted, macOS, ARM64]</span>. Jobs run as the account
        logged in on that machine.
        {here.pass.at !== null && ` Last looked ${ago(here.pass.at, Date.now())}.`}
      </p>
    </Board>
  )
}

export function QueueBoard({ here }: { here: RunnersHere }) {
  const { queue } = here
  return (
    <Board title="Waiting for a runner" icon="logs" span={4}>
      {queue.length === 0 ? (
        <p className={CAPTION}>No job is waiting.</p>
      ) : (
        <ul className={LIST}>
          {queue.map((j) => (
            <li key={j.id} className={ROW}>
              <span className={ROW_MAIN}>
                {j.url === null ? (
                  `${j.repo} · ${j.name}`
                ) : (
                  <Ext href={j.url}>
                    {j.repo} · {j.name}
                  </Ext>
                )}
                <span className={cn(MONO, 'ml-2 text-muted-foreground')}>
                  {j.labels.join(', ')}
                </span>
              </span>
              <span className={ROW_SIDE}>{duration(j.waitingSecs)}</span>
            </li>
          ))}
        </ul>
      )}
    </Board>
  )
}

export function RunsBoard({ here }: { here: RunnersHere }) {
  const { runs } = here
  return (
    <Board title="Runners" icon="logs" span={8}>
      {runs.length === 0 ? (
        <p className={CAPTION}>No runner has been started yet.</p>
      ) : (
        <ul className={LIST}>
          {runs.map((r) => (
            <li key={r.name} className={ROW}>
              <Pulse
                on={r.state !== 'ended'}
                tone={r.state === 'up' ? 'accent' : r.state === 'starting' ? 'ok' : 'muted'}
              />
              <span className={ROW_MAIN}>
                <b className="[font-weight:560]">{r.machine}</b>
                <span className="ml-1.5 text-muted-foreground">
                  {r.repo}
                  {r.job !== null && ' · '}
                  {r.job === null ? null : r.job.url === null ? (
                    r.job.name
                  ) : (
                    <Ext href={r.job.url}>{r.job.name}</Ext>
                  )}
                </span>
              </span>
              <span className={ROW_SIDE} title={r.name}>
                {r.state === 'ended'
                  ? `${r.job?.conclusion ?? r.outcome ?? 'ended'} · ${duration(r.lasted)} · ${since(r.startedAgo)} ago`
                  : r.job === null
                    ? `waiting for a job · ${duration(r.startedAgo)}`
                    : `running · ${duration(r.startedAgo)}`}
              </span>
            </li>
          ))}
        </ul>
      )}
      <p className={FOOT}>
        A runner takes one job and is gone. One that waits ten minutes with no job is stopped.
      </p>
    </Board>
  )
}

export function RunHereBoard({ here }: { here: RunnersHere }) {
  const { month } = here
  return (
    <Board title="Run here, 30 days" icon="panels" span={6}>
      <SampleRows
        rows={[
          ['Jobs', num(month.jobs)],
          ['Minutes', num(month.minutes)],
          [
            'Longest job',
            month.longest === null
              ? 'none'
              : `${month.longest.name} · ${num(month.longest.minutes)} min`,
          ],
        ]}
      />
    </Board>
  )
}
