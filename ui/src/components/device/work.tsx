import { Link } from '@tanstack/react-router'
import type { ReactNode } from 'react'
import type { ProviderReport, RunnerRun } from '../../host/controller/generated'
import { withStats } from '../../lib/agent/roster'
import { bytes, DASH, num, pct } from '../../lib/format'
import { PROVIDER_NAME } from '../../lib/providers/kinds'
import { Ago, Until } from '../ago'
import { later } from '../later'
import { NodeCommandButton } from '../node-command'
import { OutIcon } from '../out-icon'
import { deviceTo } from '../shell/open'
import { CLAUDE, plain, RUN } from '../this-computer/words'
import { Button } from '../ui/button'
import { Chip, Dot, type DotState } from '../viz'
import { Games } from './games'
import { Code, Details, type LineRow, Lines, Nothing, Wrong } from './kit'
import { State } from './overview'
import { dotOf, isLive } from './runs'
import type { View } from './view'

const RosterBoard = later(() => import('../claude/roster/board'), 'RosterBoard')

/** What runs on this computer: Claude, jobs from GitHub, games, models. */
export function Work({ v }: { v: View }) {
  return (
    <>
      <Claude v={v} />
      <Runners v={v} />
      <Games v={v} />
      <Models v={v} />
    </>
  )
}

function Claude({ v }: { v: View }) {
  const { d, here, claude } = v
  const s = d.status
  const c = s?.claude ?? d.node.claude
  const r = claude?.report ?? null
  const [tone, state] = CLAUDE[c?.state ?? 'off']
  const env = r?.server.environment_id ?? null
  const asked =
    s?.claude_restart_requested === true
      ? 'It was asked to restart.'
      : s?.claude_update_requested === true
        ? 'It was asked to update.'
        : null
  const on = c !== null && c.state !== 'off'
  const settings = deviceTo(here === null ? d.node.id : null, 'settings')
  const stale =
    c?.cli_version != null && c.server_version != null && c.cli_version !== c.server_version
  const login = r?.credentials ?? null
  const rows: LineRow[] = [
    ...(c === null
      ? []
      : [
          { k: 'Signed in', v: c.signed_in ? 'Yes' : 'No' },
          {
            k: 'Sessions',
            v:
              r?.server.max_sessions == null
                ? num(c.sessions)
                : `${num(c.sessions)} of ${num(r.server.max_sessions)}`,
          },
          ...(c.started_at === null ? [] : [{ k: 'Started', v: <Ago at={c.started_at} /> }]),
          {
            k: 'Version',
            v: c.server_version ?? c.cli_version ?? DASH,
            ...(stale
              ? { sub: `${c.cli_version ?? ''} is installed. A restart moves Claude to it.` }
              : {}),
          },
        ]),
    ...(r === null
      ? s?.policy.claude_workdir == null
        ? []
        : [{ k: 'Works in', v: <Code>{s.policy.claude_workdir}</Code> }]
      : [
          {
            k: 'Works in',
            v: <Code>{r.workdir}</Code>,
            ...(r.workdir_via === null ? {} : { sub: `Chosen as the ${r.workdir_via}.` }),
          },
          ...(login?.subscription_type == null
            ? []
            : [
                {
                  k: 'Plan',
                  v: `${plain(login.subscription_type)}${login.rate_limit_tier === null ? '' : `, ${login.rate_limit_tier}`}`,
                },
              ]),
          ...(login?.expires_at == null
            ? []
            : [{ k: 'Its key renews', v: <Until at={login.expires_at} /> }]),
          ...(login?.refresh_expires_at == null
            ? []
            : [{ k: 'Sign in again', v: <Until at={login.refresh_expires_at} /> }]),
          ...(login?.store === 'keychain'
            ? [{ k: 'Its sign-in', v: 'In the Mac’s Keychain, which keeps the dates to itself' }]
            : []),
          ...(r.settings.model === null ? [] : [{ k: 'Usual model', v: r.settings.model }]),
          ...(r.settings.effort_level === null
            ? []
            : [{ k: 'Usual effort', v: plain(r.settings.effort_level) }]),
          ...(r.server.spawn_mode === null
            ? []
            : [{ k: 'A new session runs', v: plain(r.server.spawn_mode) }]),
          {
            k: 'Restarts',
            v: num(r.restarts),
            ...(r.last_exit === null ? {} : { sub: <LastExit text={r.last_exit} /> }),
          },
          { k: 'Runs as', v: <Code>{r.user}</Code> },
          { k: 'Its home', v: <Code>{r.home}</Code> },
          {
            k: 'Its command',
            v: <Code>{r.path}</Code>,
            ...(r.install_method === null ? {} : { sub: `The ${r.install_method} install.` }),
          },
          ...(env === null ? [] : [{ k: 'At claude.ai', v: <Code copy>{env}</Code> }]),
          ...(r.log === null ? [] : [{ k: 'Its log', v: <Code>{r.log}</Code> }]),
          ...(r.pid === null ? [] : [{ k: 'Process', v: num(r.pid) }]),
          ...(r.last_update === null
            ? []
            : [
                {
                  k: 'Last update',
                  v: <Ago at={r.last_update.at} />,
                  sub:
                    r.last_update.from !== null &&
                    r.last_update.to !== null &&
                    r.last_update.from !== r.last_update.to
                      ? `${r.last_update.from} to ${r.last_update.to}. ${r.last_update.detail}`
                      : r.last_update.detail,
                },
              ]),
        ]),
  ]
  return (
    <>
      <Details
        title="Claude"
        place="device/work#Claude"
        aside={<State dot={dotOf(tone)}>{state}</State>}
      >
        {c === null || !on ? (
          <Nothing>
            {s !== null && !s.tray.reporting && s.policy.claude_remote_control
              ? 'Nobody is logged in there, and Claude runs with their sign-in.'
              : 'Turned on, Claude works here and you drive it from claude.ai or your phone.'}{' '}
            <Link {...settings}>Settings</Link>
          </Nothing>
        ) : (
          <>
            {c.detail !== null && <Wrong>{plain(c.detail)}</Wrong>}
            {r?.last_line != null && c.state !== 'running' && (
              <p className="m-0 text-ui text-muted-foreground">It last said: {r.last_line}</p>
            )}
            {claude?.reportError != null && here === null && (
              <Nothing>The rest was not read: {claude.reportError}</Nothing>
            )}
            <Lines rows={rows} />
            <div className="flex flex-wrap items-center gap-2">
              {env !== null && (
                <Button asChild variant="outline">
                  <a
                    href={`https://claude.ai/code?environment=${env}`}
                    target="_blank"
                    rel="noreferrer"
                  >
                    New session <OutIcon />
                  </a>
                </Button>
              )}
              {here === null ? (
                <>
                  <NodeCommandButton id={d.node.id} command="claude_update" label="Update Claude" />
                  <NodeCommandButton
                    id={d.node.id}
                    command="claude_restart"
                    label="Restart"
                    note="Restarting ends its sessions."
                  />
                </>
              ) : (
                <>
                  <Button
                    variant="outline"
                    disabled={here.busy}
                    onClick={() => here.ask({ do: 'update_claude' })}
                  >
                    Update Claude
                  </Button>
                  <Button
                    variant="outline"
                    disabled={here.busy}
                    onClick={() => here.ask({ do: 'restart_claude' })}
                  >
                    Restart
                  </Button>
                  <Button variant="ghost" onClick={() => here.ask({ do: 'open_claude_log' })}>
                    Open its log
                  </Button>
                  <span className="text-ui text-muted-foreground">
                    {asked ?? 'Restarting ends its sessions.'}
                  </span>
                </>
              )}
            </div>
          </>
        )}
      </Details>
      {claude !== null && on && (
        <div className="border-border border-t pt-6 pb-8" data-place="device/work#Sessions">
          <RosterBoard
            roster={claude.roster}
            sessions={withStats(r?.sessions ?? [], claude.roster?.session_stats ?? [])}
            node={d.node.id}
            holds={null}
            missing={claude.status === null ? (claude.error ?? 'it is away') : claude.rosterMissing}
            errors={claude.roster?.errors ?? []}
          />
        </div>
      )}
    </>
  )
}

/** "exit 1 after 1 s at <time>", with the time as an age. */
function LastExit({ text }: { text: string }) {
  const [, what, at] = /^(.*) at (\d{4}-\d\d-\d\dT\S+)$/.exec(text) ?? []
  if (what === undefined || at === undefined) return `The last one ended: ${text}`
  return (
    <>
      The last one ended <Ago at={at} />: {what}
    </>
  )
}

/** What a finished job says, or what a live one does. */
function Run({ run }: { run: RunnerRun }) {
  const [tone, state] = RUN[run.phase]
  const live = isLive(run)
  return (
    <li className="border-border border-t py-3 first:border-t-0 first:pt-0">
      <div className="flex items-center gap-3">
        <Dot state={live ? 'run' : dotOf(tone)} />
        <b className="min-w-0 flex-1 truncate text-body font-semibold">{run.job ?? run.name}</b>
        <span className="flex-none text-ui text-muted-foreground">
          {live ? (run.step ?? 'Starting') : state}
        </span>
      </div>
      <p className="m-0 mt-0.5 ml-5 text-ui text-muted-foreground tabular-nums">
        {run.repo}
        {live ? (
          <>
            , started <Ago at={run.started_at} />. {pct(run.cpu_percent)} of a processor,{' '}
            {bytes(run.memory_bytes)}
          </>
        ) : (
          run.ended_at !== null && (
            <>
              , <Ago at={run.ended_at} />
            </>
          )
        )}
        {!live && run.message !== '' && `. ${run.message}`}
      </p>
      {live && run.log_tail.length > 0 && (
        <pre className="m-0 mt-2.5 ml-5 max-h-44 overflow-auto rounded-lg bg-raised p-3 font-mono text-axis [overflow-wrap:anywhere] whitespace-pre-wrap">
          {run.log_tail.slice(-8).join('\n')}
        </pre>
      )}
    </li>
  )
}

function Runners({ v }: { v: View }) {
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
        {r.version === null ? 'GitHub’s runner is not here yet' : `GitHub’s runner ${r.version}`}
        {r.user !== null && `, as ${r.user}`}.{' '}
        {r.release !== 'failed' && r.release_message !== '' && r.release_message}
      </p>
    </Details>
  )
}

function Models({ v }: { v: View }) {
  const { providers, node, status } = v.d
  if (providers === null || status === null) return null
  if (providers.length === 0)
    return (
      <Details title="Models" place="device/work#Models" aside={<State dot="off">None</State>}>
        <Nothing>
          No model server here. One is installed from{' '}
          <Link to="/c/$category" params={{ category: 'ai' }} search={{ tab: 'providers' }}>
            Models on the server
          </Link>
          .
        </Nothing>
      </Details>
    )
  return providers.map((p) => (
    <Provider key={`${p.kind}${String(p.port)}`} p={p} machine={`${node.id}:${p.kind}`} />
  ))
}

function Provider({ p, machine }: { p: ProviderReport; machine: string }) {
  const [dot, state]: [DotState, string] = !p.running
    ? ['off', p.manual_off ? 'Turned off' : 'Stopped']
    : p.healthy
      ? ['ok', 'Running']
      : ['warn', 'Not healthy']
  const busy = p.lifecycle !== null && p.lifecycle.phase !== 'done' ? p.lifecycle : null
  const here = p.models?.filter((m) => m.downloaded).length
  const rows: { k: string; v: ReactNode }[] = [
    ...p.loaded.map((m) => ({
      k: 'Ready now',
      v: m.id,
      id: `loaded${m.id}`,
    })),
    ...p.downloads.map((m) => ({
      k: 'Downloading',
      v: `${m.model}, ${pct(m.percent)}`,
      id: `down${m.model}`,
    })),
    { k: 'Models here', v: here === undefined ? 'Not read' : num(here) },
    { k: 'Version', v: p.version ?? DASH },
    ...p.backends.map((b) => ({
      k: 'Runs them with',
      v: [b.recipe, b.backend, b.version].filter(Boolean).join(', '),
      id: `with${b.recipe}${b.backend}`,
    })),
    { k: 'Port', v: String(p.port) },
    ...(p.owner === null ? [] : [{ k: 'Runs as', v: p.owner }]),
    ...(p.startup === null ? [] : [{ k: 'Starts', v: plain(p.startup) }]),
  ]
  return (
    <Details
      title={p.kind === 'unknown' ? 'A model server' : PROVIDER_NAME[p.kind]}
      place="device/work#Models"
      note="Models"
      aside={<State dot={dot}>{state}</State>}
    >
      {p.error !== null && <Wrong>{p.error}</Wrong>}
      {p.no_user_session && <Wrong>Nobody is logged in there, so it cannot start.</Wrong>}
      {busy !== null && (
        <p className="m-0 text-ui">
          <Chip>{plain(busy.phase)}</Chip> {busy.message}
        </p>
      )}
      <Lines rows={rows} />
      <p className="m-0 text-ui">
        <Link to="/c/$category" params={{ category: 'ai' }} search={{ tab: 'providers', machine }}>
          Its models and its power
        </Link>
      </p>
    </Details>
  )
}
