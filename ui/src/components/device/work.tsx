import { Link } from '@tanstack/react-router'
import { type ReactNode, useState } from 'react'
import type { ProviderReport } from '../../host/controller/generated'
import { withStats } from '../../lib/agent/roster'
import { DASH, num, pct } from '../../lib/format'
import { PROVIDER_NAME } from '../../lib/providers/kinds'
import { Ago, Until } from '../ago'
import { later } from '../later'
import { NodeCommandButton } from '../node-command'
import { OutIcon } from '../out-icon'
import { type Asked, AskFirst } from '../settings/ask-first'
import { deviceTo } from '../shell/open'
import { CLAUDE, plain } from '../this-computer/words'
import { Button } from '../ui/button'
import { Chip, type DotState } from '../viz'
import { Apps } from './apps'
import { Games } from './games'
import { Runners } from './jobs'
import { Code, Details, type LineRow, Lines, Nothing, Wrong } from './kit'
import { State } from './overview'
import { dotOf } from './runs'
import type { View } from './view'

const RESTARTS = {
  title: 'Restart Claude?',
  detail:
    'Its open sessions end, with anything they are doing. The conversations are kept on that computer.',
  yes: 'Restart',
}

const RosterBoard = later(() => import('../claude/roster/board'), 'RosterBoard')

/** What runs on this computer: Claude, apps, jobs from GitHub, games, models. */
export function Work({ v }: { v: View }) {
  return (
    <>
      <Claude v={v} />
      <Apps v={v} />
      <Runners v={v} />
      <Games v={v} />
      <Models v={v} />
    </>
  )
}

/** "opus[1m]" is Opus with a memory of a million words' parts. */
const modelWords = (m: string): string =>
  plain(m.replace(/\[1m\]$/i, '')) + (/\[1m\]$/i.test(m) ? ', long memory' : '')

/** A line of its own, as a sentence: code marks belong to a terminal. */
const said = (s: string): string => s.replaceAll('`', '').replace(/^./, (x) => x.toUpperCase())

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
  const [asking, setAsking] = useState<Asked | null>(null)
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
          ...(r.settings.model === null
            ? []
            : [{ k: 'Usual model', v: modelWords(r.settings.model) }]),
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
          ...(env === null ? [] : [{ k: 'At claude.ai', code: env }]),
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
            {c.detail !== null &&
              // Asleep, it is what it last said and not a fault of now.
              (here === null && d.node.connected === false ? (
                <Nothing>{said(c.detail)}, when last seen.</Nothing>
              ) : (
                <Wrong>{said(c.detail)}</Wrong>
              ))}
            {r?.last_line != null && c.state !== 'running' && (
              <p className="m-0 text-ui text-muted-foreground">It last said: {said(r.last_line)}</p>
            )}
            {claude?.reportError != null && here === null && (
              <Nothing>The rest was not read: {claude.reportError}</Nothing>
            )}
            <Lines rows={rows} />
            <div className="flex flex-wrap items-center gap-2">
              {env !== null && (
                <Button asChild size="sm" variant="outline">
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
                  <NodeCommandButton
                    id={d.node.id}
                    command="claude_update"
                    label="Update Claude"
                    doing="Asking it"
                    done="Claude is updating there."
                  />
                  <NodeCommandButton
                    id={d.node.id}
                    command="claude_restart"
                    label="Restart"
                    doing="Asking it"
                    done="Claude is restarting there."
                    note="Restarting ends its sessions."
                    ask={RESTARTS}
                  />
                </>
              ) : (
                <>
                  <Button
                    size="sm"
                    variant="outline"
                    disabled={here.busy}
                    onClick={() => here.ask({ do: 'update_claude' })}
                  >
                    Update Claude
                  </Button>
                  <Button
                    size="sm"
                    variant="outline"
                    disabled={here.busy}
                    onClick={() =>
                      setAsking({ ...RESTARTS, go: () => here.ask({ do: 'restart_claude' }) })
                    }
                  >
                    Restart
                  </Button>
                  <Button
                    size="sm"
                    variant="ghost"
                    onClick={() => here.ask({ do: 'open_claude_log' })}
                  >
                    Open its log
                  </Button>
                  <span className="text-ui text-muted-foreground">
                    {asked ?? 'Restarting ends its sessions.'}
                  </span>
                  <AskFirst asked={asking} onClose={() => setAsking(null)} />
                </>
              )}
            </div>
          </>
        )}
      </Details>
      {claude !== null && on && (
        <div className="border-border border-t pb-6" data-place="device/work#Sessions">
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
  if (what === undefined || at === undefined) return `The last one ended: ${said(text)}`
  return (
    <>
      The last one ended <Ago at={at} />: {what}
    </>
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
            Models on the home computer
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
