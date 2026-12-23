import { Link } from '@tanstack/react-router'
import { ChevronRight } from 'lucide-react'
import type { ReactNode } from 'react'
import type { Disk, Session } from '../../host/controller/generated'
import type { DevicePart, DeviceTab } from '../../lib/devices'
import { bytes, duration, num, pct, rate } from '../../lib/format'
import { PROVIDER_NAME } from '../../lib/providers/kinds'
import { Ago } from '../ago'
import { deviceTo } from '../shell/open'
import { gameWords, linkWords, tunnelWords } from '../this-computer/words'
import { Dot, type DotState, Progress, Section, Trend } from '../viz'
import { Code, Face, type LineRow, Lines, Nothing, OpenRow } from './kit'
import { isLive } from './runs'
import { disksOf, type View } from './view'

/** A computer's first page: what works on it now, how full it is, and how it is connected. */
export function Overview({ v }: { v: View }) {
  const to = (tab: DeviceTab, part?: DevicePart) =>
    deviceTo(v.here === null ? v.d.node.id : null, tab, part)
  return (
    <div className="flex flex-col gap-11">
      <WorkingNow v={v} to={to} />
      <div className="grid gap-x-14 gap-y-11 @min-[48rem]/page:grid-cols-2">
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
          face={<Face src={`/icon-${p.kind}.png`} />}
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
        name={r.job ?? r.name}
        sub={r.repo}
        side={r.step ?? 'Starting'}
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
        <Link {...to('work')} className="text-muted-foreground hover:text-foreground">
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

export const gameIcon = (id: string): string =>
  id === 'league' ? '/icon-league-of-legends.svg' : '/icon-age-of-empires.svg'

function Level({
  name,
  value,
  share,
  to,
  low = false,
}: {
  name: string
  value: string
  share: number | null
  to: ReturnType<typeof deviceTo>
  low?: boolean
}) {
  return (
    <li className="border-border border-t first:border-t-0">
      <Link
        {...to}
        className="-mx-3 grid min-h-12 grid-cols-[115px_minmax(60px,1fr)_auto_16px] items-center gap-x-4 rounded-lg px-3 py-2 text-foreground no-underline hover:bg-raised hover:no-underline max-rail:grid-cols-[minmax(0,1fr)_auto_16px] max-rail:gap-y-1.5"
      >
        <b className="text-body font-semibold">{name}</b>
        <Progress
          pct={share}
          tone={low || (share !== null && share >= 90) ? 'bad' : undefined}
          className="max-rail:order-4 max-rail:col-span-2"
        />
        <span className="text-right text-body text-muted-foreground tabular-nums">{value}</span>
        <ChevronRight className="size-4 text-faint" />
      </Link>
    </li>
  )
}

/** What is not free: on a Mac the used figure is of one part of the disk alone. */
const fullness = (d: Disk): number | null =>
  d.free_bytes === null
    ? shareOf(d.used_bytes, d.total_bytes)
    : d.total_bytes === null
      ? null
      : (1 - d.free_bytes / d.total_bytes) * 100

const shareOf = (used: number | null, of: number | null): number | null =>
  used === null || of === null || of === 0 ? null : (used / of) * 100

/** The disk that is fullest: the one to look at. */
function RightNow({ v, to }: { v: View; to: To }) {
  const t = v.d.telemetry
  if (t === null) return null
  const disks = disksOf(t).sort((a, b) => (fullness(b) ?? 0) - (fullness(a) ?? 0))
  const disk = disks[0]
  const b = t.battery
  return (
    <Section
      title={v.here === null && v.d.node.connected === false ? 'When last seen' : 'Right now'}
      place="device/overview#Right now"
    >
      <ul className="m-0 list-none p-0">
        <Level
          name="Processor"
          value={pct(t.cpu.usage_pct)}
          share={t.cpu.usage_pct}
          to={to('machine')}
        />
        <Level
          name="Memory"
          value={`${bytes(t.memory.used_bytes)} of ${bytes(t.memory.total_bytes)}`}
          share={shareOf(t.memory.used_bytes, t.memory.total_bytes)}
          to={to('machine', 'memory')}
        />
        {disk !== undefined && (
          <Level
            name={disks.length === 1 ? 'Storage' : (disk.name ?? disk.mount)}
            value={`${bytes(disk.free_bytes)} free of ${bytes(disk.total_bytes)}`}
            share={fullness(disk)}
            to={to('machine', 'storage')}
          />
        )}
        {b !== null && (
          <Level
            name="Battery"
            value={`${pct(b.percent, 0)}${b.charging === true ? ', charging' : ''}`}
            share={b.percent}
            low={b.percent !== null && b.percent < 15 && b.charging !== true}
            to={to('machine')}
          />
        )}
      </ul>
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
    { k: 'Daedalus', v: s?.version ?? n.agentVersion },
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
      <Trend values={both} height={72} empty="Nothing moves until this computer is connected." />
      <p className="m-0 flex flex-wrap justify-between gap-x-6 text-ui text-muted-foreground tabular-nums">
        <span>Peak {rate(Math.max(0, ...both))}</span>
        <span>
          {bytes(t.sent.bytes)} sent and {bytes(t.received.bytes)} received since it started
        </span>
      </p>
    </Section>
  )
}
