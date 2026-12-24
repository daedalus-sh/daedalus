import { Link } from '@tanstack/react-router'
import type { ReactNode } from 'react'
import type { Disk, Session } from '../../host/controller/generated'
import { called } from '../../lib/agent/updates'
import { cn } from '../../lib/cn'
import type { DevicePart, DeviceTab } from '../../lib/devices'
import { bytes, duration, num, pct, rate } from '../../lib/format'
import { markOf } from '../../lib/marks'
import { PROVIDER_NAME } from '../../lib/providers/kinds'
import { Ago } from '../ago'
import { Level as OverTime } from '../figure'
import { deviceTo } from '../shell/open'
import { gameWords, linkWords, tunnelWords } from '../this-computer/words'
import { Dot, type DotState, Section } from '../viz'
import { NothingYet } from './allowed'
import { Code, Face, type LineRow, Lines, Nothing, OpenRow } from './kit'
import { Level, LevelList } from './level'
import { isLive, stepSaid } from './runs'
import { disksOf, type View } from './view'

/** A computer's first page: what works on it now, how full it is, and how it is connected. */
export function Overview({ v }: { v: View }) {
  const to = (tab: DeviceTab, part?: DevicePart) =>
    deviceTo(v.here === null ? v.d.node.id : null, tab, part)
  return (
    <div className="flex flex-col gap-11">
      <NothingYet v={v} />
      <WorkingNow v={v} to={to} />
      <div
        className={cn(
          'grid gap-x-14 gap-y-11',
          v.d.telemetry !== null && '@min-[48rem]/page:grid-cols-2',
        )}
      >
        <RightNow v={v} to={to} />
        <Connection v={v} />
      </div>
      <Traffic v={v} />
    </div>
  )
}

type To = (tab: DeviceTab, part?: DevicePart) => ReturnType<typeof deviceTo>

/** Two sessions side by side; the rest are a line away. */
const TILES = 2

/** "nixos", from what the session is called or where it runs. */
const sessionName = (s: Session): string =>
  s.name ?? s.cwd?.split(/[\\/]/).filter(Boolean).at(-1) ?? 'A session'

function WorkingNow({ v, to }: { v: View; to: To }) {
  const { d, here, claude } = v
  const s = d.status
  const titles = new Map(claude?.roster?.transcripts.map((t) => [t.id, t.title]))
  const sessions = (claude?.report?.sessions ?? [])
    .filter((x) => x.alive)
    .sort((a, b) => Number(b.status === 'busy') - Number(a.status === 'busy'))
  const count = s?.claude?.sessions ?? sessions.length
  const rows: ReactNode[] = []
  if (sessions.length === 0 && count > 0)
    rows.push(
      <OpenRow
        key="claude"
        to={to('work')}
        face={<Face src="/icon-claude.svg" />}
        name="Claude"
        side={`${num(count)} ${count === 1 ? 'session' : 'sessions'}`}
      />,
    )
  for (const p of d.providers ?? [])
    for (const m of p.loaded)
      rows.push(
        <OpenRow
          key={`${p.kind}${m.id}`}
          to={to('work')}
          face={<Face src={markOf(p.kind) ?? '/icon.svg'} />}
          name={m.id}
          sub={`${p.kind === 'unknown' ? 'A model server' : PROVIDER_NAME[p.kind]} has it ready`}
        />,
      )
  for (const r of (s?.runners?.runs ?? []).filter(isLive))
    rows.push(
      <OpenRow
        key={r.name}
        to={to('work')}
        face={<Face src="/icon-github.svg" invert />}
        name={r.job ?? 'A job from GitHub'}
        sub={r.repo}
        side={stepSaid(r.step)}
      />,
    )
  for (const [id, g] of Object.entries(here?.c.dashboard?.games ?? {}))
    if (g.running)
      rows.push(
        <OpenRow
          key={id}
          to={to('work')}
          face={<Face src={gameIcon(id)} />}
          name={g.name}
          sub={g.detail ?? undefined}
          side={gameWords(g)[1]}
        />,
      )
  if (s === null) return null
  return (
    <Section
      title="Working now"
      place="device/overview#Working now"
      aside={
        <Link
          {...to('work')}
          className="relative text-muted-foreground hover:text-foreground max-rail:after:absolute max-rail:after:-inset-x-2 max-rail:after:-inset-y-3.5"
        >
          All of its work
        </Link>
      }
    >
      {sessions.length === 0 && rows.length === 0 && <Nothing>Nothing right now.</Nothing>}
      {sessions.length > 0 && (
        <ul className="m-0 grid list-none gap-3 p-0 @min-[36rem]/board:grid-cols-2">
          {sessions.slice(0, TILES).map((x) => (
            <li key={x.pid} className="min-w-0">
              <Link
                {...to('work')}
                className="flex h-full min-w-0 flex-col gap-1 rounded-xl bg-raised px-4 py-3.5 text-foreground no-underline hover:bg-lifted hover:no-underline"
              >
                <b className="truncate text-body font-semibold">
                  {titles.get(x.transcript_id ?? '') ?? sessionName(x)}
                </b>
                <span className="flex items-center gap-2 text-ui text-muted-foreground">
                  <Dot state={x.status === 'busy' ? 'run' : 'warn'} />
                  {x.status === 'busy' ? 'Claude is working' : 'Waiting for you'}
                  {x.last_activity_at !== null && x.status !== 'busy' && (
                    <span className="tabular-nums">
                      <Ago at={x.last_activity_at} />
                    </span>
                  )}
                </span>
              </Link>
            </li>
          ))}
        </ul>
      )}
      {sessions.length > TILES && (
        <p className="m-0 text-ui text-muted-foreground">
          And {num(sessions.length - TILES)} more in{' '}
          <Link {...to('work')} className="font-medium">
            Work
          </Link>
          .
        </p>
      )}
      {rows.length > 0 && <ul className="m-0 list-none p-0">{rows}</ul>}
    </Section>
  )
}

export const gameIcon = (id: string): string => markOf(id) ?? '/icon.svg'

/** What is not free: on a Mac the used figure is of one part of the disk alone. */
const fullness = (d: Disk): number | null =>
  d.free_bytes === null
    ? shareOf(d.used_bytes, d.total_bytes)
    : d.total_bytes === null
      ? null
      : (1 - d.free_bytes / d.total_bytes) * 100

const shareOf = (used: number | null, of: number | null): number | null =>
  used === null || of === null || of === 0 ? null : (used / of) * 100

const hot = (share: number | null) => share !== null && share >= 90

/** The disk that is fullest: the one to look at. */
function RightNow({ v, to }: { v: View; to: To }) {
  const t = v.d.telemetry
  if (t === null) return null
  const disks = disksOf(t).sort((a, b) => (fullness(b) ?? 0) - (fullness(a) ?? 0))
  const disk = disks[0]
  const b = t.battery
  const used = shareOf(t.memory.used_bytes, t.memory.total_bytes)
  return (
    <Section
      title={v.here === null && v.d.node.connected === false ? 'When last seen' : 'Right now'}
      place="device/overview#Right now"
    >
      <LevelList>
        {t.cpu.usage_pct !== null && (
          <Level
            name="Processor"
            value={pct(t.cpu.usage_pct)}
            share={t.cpu.usage_pct}
            low={hot(t.cpu.usage_pct)}
            to={to('machine')}
          />
        )}
        {used !== null && (
          <Level
            name="Memory"
            value={`${bytes(t.memory.used_bytes)} of ${bytes(t.memory.total_bytes)}`}
            share={used}
            low={hot(used)}
            to={to('machine', 'memory')}
          />
        )}
        {disk !== undefined && (
          <Level
            name={disks.length === 1 ? 'Storage' : (disk.name ?? disk.mount)}
            value={`${bytes(disk.free_bytes)} free of ${bytes(disk.total_bytes)}`}
            share={fullness(disk)}
            low={hot(fullness(disk))}
            to={to('machine', 'storage')}
          />
        )}
        {b !== null && b.percent !== null && (
          <Level
            name="Battery"
            value={`${pct(b.percent, 0)}${b.charging === true ? ', charging' : ''}`}
            share={b.percent}
            low={b.percent !== null && b.percent < 15 && b.charging !== true}
            to={to('machine')}
          />
        )}
      </LevelList>
    </Section>
  )
}

const DOT: Record<string, DotState> = { ok: 'ok', warn: 'warn', bad: 'bad', muted: 'off' }

export function Connection({ v }: { v: View }) {
  const { d, here } = v
  const { node: n, status: s } = d
  const l = s?.controller ?? null
  const words = here === null ? null : linkWords(here.c)
  // Away, what it last said of its way home is no longer so.
  const tunnel = here === null && n.connected !== true ? null : (l?.tunnel ?? null)
  const state: ReactNode =
    words !== null ? (
      <State dot={DOT[words.tone] ?? 'off'}>{words.title}</State>
    ) : n.connected === null ? (
      <State dot="off">Not known now</State>
    ) : n.connected ? (
      <State dot="ok">Connected</State>
    ) : (
      <State dot="off">
        Away, last seen <Ago at={n.lastSeenAt} />
      </State>
    )
  const rows: LineRow[] = [
    { k: 'State', v: state },
    ...(l?.since == null || n.connected !== true ? [] : [{ k: 'Since', v: <Ago at={l.since} /> }]),
    ...(n.lanIp === null ? [] : [{ k: 'On the network', v: <Code>{n.lanIp}</Code> }]),
    { k: 'Daedalus', v: called(s?.version ?? n.agentVersion, s) },
    ...(tunnel === null
      ? []
      : [
          {
            k: 'Away from home',
            v: <State dot={DOT[tunnelWords(tunnel)[0]] ?? 'off'}>{tunnelWords(tunnel)[1]}</State>,
          },
        ]),
    ...(s?.os_uptime_secs == null || (here === null && n.connected !== true)
      ? []
      : [{ k: 'Running for', v: duration(s.os_uptime_secs) }]),
  ]
  return (
    <Section title="Connection" place="device/overview#Connection">
      <Lines rows={rows} />
    </Section>
  )
}

export function State({ dot, children }: { dot: DotState; children: ReactNode }) {
  return (
    <span className="inline-flex items-center gap-2">
      <Dot state={dot} />
      <span>{children}</span>
    </span>
  )
}

/** What this computer and the server say to each other: counted on this computer alone. */
function Traffic({ v }: { v: View }) {
  const t = v.here?.c.dashboard?.traffic ?? null
  if (v.here === null || t === null) return null
  // The last one is still filling.
  const past = t.history.slice(0, -1)
  const per = t.bucket_secs || 1
  const now = past.at(-1)
  const both = past.map((b) => (b.sent + b.received) / per)
  return (
    <Section
      title="To and from the server"
      place="device/overview#To and from the server"
      aside={now === undefined ? undefined : rate((now.sent + now.received) / per)}
    >
      <OverTime
        title="The last 10 minutes"
        values={both}
        hours={(both.length * per) / 3600}
        show={rate}
      />
      <p className="m-0 text-ui text-muted-foreground tabular-nums">
        {bytes(t.sent.bytes)} sent and {bytes(t.received.bytes)} received since it started
      </p>
    </Section>
  )
}
