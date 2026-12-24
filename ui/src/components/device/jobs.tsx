import { Link } from '@tanstack/react-router'
import type { RunnerRun } from '../../host/controller/generated'
import { bytes, num, pct } from '../../lib/format'
import { Ago } from '../ago'
import { deviceTo } from '../shell/open'
import { RUN } from '../this-computer/words'
import { Dot } from '../viz'
import { Details, Nothing, Wrong } from './kit'
import { State } from './overview'
import { dotOf, isLive, stepSaid } from './runs'
import type { View } from './view'

/** What a finished job says, or what a live one does. */
function Run({ run }: { run: RunnerRun }) {
  const [tone, state] = RUN[run.phase]
  const live = isLive(run)
  return (
    <li className="border-border border-t py-3 first:border-t-0 first:pt-0">
      <div className="flex items-center gap-3">
        <Dot state={live ? 'run' : dotOf(tone)} />
        <b className="min-w-0 flex-1 truncate text-body font-semibold">
          {run.job ?? 'A job from GitHub'}
        </b>
        <span className="flex-none text-ui text-muted-foreground">
          {live ? stepSaid(run.step) : state}
        </span>
      </div>
      <p className="m-0 mt-0.5 ml-5 text-ui text-muted-foreground tabular-nums">
        {run.repo}
        {live ? (
          <>
            {run.repo === '' ? 'Started' : ', started'} <Ago at={run.started_at} />.{' '}
            {run.cpu_percent !== null && `${pct(run.cpu_percent)} of a processor, `}
            {bytes(run.memory_bytes)}
          </>
        ) : (
          run.ended_at !== null && (
            <>
              , <Ago at={run.ended_at} />
            </>
          )
        )}
        {/* Of one that went well it only says that again. */}
        {!live &&
          run.phase !== 'finished' &&
          run.message !== '' &&
          `. ${run.message.charAt(0).toUpperCase()}${run.message.slice(1)}`}
      </p>
      {live && run.log_tail.length > 0 && (
        <pre className="m-0 mt-2.5 ml-5 max-h-44 overflow-auto rounded-lg bg-raised p-3 font-mono text-axis [overflow-wrap:anywhere] whitespace-pre-wrap">
          {run.log_tail.slice(-8).join('\n')}
        </pre>
      )}
    </li>
  )
}

/** The jobs GitHub hands to this computer. */
export function Runners({ v }: { v: View }) {
  const { d, here } = v
  const r = d.status?.runners ?? null
  // Only a Mac takes jobs.
  if (d.node.os !== 'macos') return null
  const settings = deviceTo(here === null ? d.node.id : null, 'settings')
  if (r === null || !r.enabled)
    return (
      <Details
        title="Jobs from GitHub"
        place="device/work#Jobs from GitHub"
        aside={<State dot="off">Off</State>}
      >
        <Nothing>
          Turned on, builds that ask for a Mac run here. <Link {...settings}>Settings</Link>
        </Nothing>
      </Details>
    )
  const wrong = r.release === 'failed' ? r.release_message : r.blocked
  const live = r.runs.filter(isLive).length
  return (
    <Details
      title="Jobs from GitHub"
      place="device/work#Jobs from GitHub"
      aside={`${num(live)} of ${num(r.slots)} running`}
    >
      {wrong !== null && <Wrong>{wrong}</Wrong>}
      {r.runs.length === 0 ? (
        <Nothing>No jobs yet. GitHub hands them to this computer.</Nothing>
      ) : (
        <ul className="m-0 list-none p-0">
          {[...r.runs].reverse().map((run) => (
            <Run key={run.name + run.started_at} run={run} />
          ))}
        </ul>
      )}
      <p className="m-0 text-ui text-muted-foreground">
        {r.version === null
          ? 'GitHub’s own runner is not here yet'
          : `Run by GitHub’s own runner ${r.version.replace(/^v/, '')}`}
        {r.user !== null && `, as ${r.user}`}.{' '}
        {r.release !== 'failed' && r.release_message !== '' && r.release_message}
      </p>
    </Details>
  )
}
