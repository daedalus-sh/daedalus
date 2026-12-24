import { Link, type NavigateOptions } from '@tanstack/react-router'
import {
  Activity,
  ArrowDownToLine,
  Hammer,
  HardDrive,
  Layers,
  Network,
  RotateCw,
  ScrollText,
  Sparkles,
} from 'lucide-react'
import type { ReactNode } from 'react'
import type { Run } from '../../host/controller/generated'
import { cn } from '../../lib/cn'
import { bytes, duration, num, pct, since } from '../../lib/format'
import { timeOf } from '../../lib/home'
import { sum } from '../../lib/log-counts'
import { FULL, poolName } from '../../lib/pools'
import { PartDrawing } from '../hardware/drawing'
import { useParts } from '../hardware/use-parts'
import { useVerdict, useWaiting } from '../home/reads'
import { Rows } from '../home/rows'
import { ServerPage } from '../parts'
import { useNow } from '../poll'
import { useWait } from '../together'
import { Dot, Progress, Section } from '../viz'
import { MadeOf } from './made-of'
import { Line, unread } from './overview-line'
import {
  useBackups,
  useBuilder,
  useGateway,
  useHost,
  useLastHour,
  useMemory,
  useNetwork,
  usePools,
  useRuns,
} from './reads'
import { VerdictLine } from './verdict-line'

// The server: the machine itself with its four figures, then a line for each of its eight pages.

export function Overview() {
  return (
    <ServerPage page="/server" state={<VerdictLine />}>
      <Machine />
      <div className="mt-11 grid grid-cols-2 gap-x-12 gap-y-11 @max-[60rem]/page:gap-x-10 @max-[52rem]/page:grid-cols-1">
        <HowItIs />
        <WhatItDoes />
      </div>
      <MadeOf of="server" />
    </ServerPage>
  )
}

/* ── the machine ──────────────────────────────────────────────────────── */

export const page = (category: string, tab: string): NavigateOptions => ({
  to: '/c/$category',
  params: { category },
  search: { tab },
})

/** The four lines from the figures to the place in the picture they are about. */
const WIRES = [
  { line: '176,46 452,46 533,60', x: 533, y: 60 },
  { line: '176,206 366,206 448,196', x: 448, y: 196 },
  { line: '896,46 716,46 547,143', x: 547, y: 143 },
  { line: '896,206 736,206 622,222', x: 622, y: 222 },
]

/** Where the server itself stands: in the middle of its figures, or above them. */
const MACHINE =
  'absolute top-2 left-[calc(50%-170px)] w-[340px] @max-[60rem]/page:static @max-[60rem]/page:col-span-2 @max-[60rem]/page:w-[270px] @max-[60rem]/page:justify-self-center max-rail:w-[240px]!'

function Machine() {
  const asked = useHost()
  const host = asked.value
  useWait(host === null && !asked.failed)
  const memory = useMemory()
  const disks = usePools()
  const pools = disks.value
  const runs = useRuns()
  const restart = nextRestart(runs.value?.runs)
  const hot = host === null ? null : Math.max(0, ...host.temps.map((t) => t.value))
  const named = (pools?.pools ?? []).map((p) => ({
    ...p,
    says: poolName(p, pools?.datasets ?? []),
  }))
  const system = named.find((p) => p.says === 'System disk') ?? named[0]
  const other = named.find((p) => p !== system)
  const parts = useParts()
  const box = parts.server('case')?.photo ?? null
  return (
    <div className="relative h-[312px] @max-[60rem]/page:grid @max-[60rem]/page:h-auto @max-[60rem]/page:grid-cols-2 @max-[60rem]/page:gap-x-10 @max-[60rem]/page:gap-y-5 max-rail:gap-x-3.5!">
      {box !== null ? (
        <img
          src={box.src}
          width={box.width}
          height={box.height}
          alt="The server"
          className={cn(MACHINE, 'h-auto max-h-[304px] object-contain')}
        />
      ) : (
        parts.known && <PartDrawing kind="case" className={cn(MACHINE, 'h-[290px] p-4')} />
      )}
      <div
        aria-hidden="true"
        className="absolute inset-y-0 right-44 left-44 overflow-hidden @max-[60rem]/page:hidden"
      >
        <svg
          viewBox="0 0 1072 312"
          className="absolute top-0 left-[calc(50%-536px)] h-[312px] w-[1072px] fill-none stroke-faint"
        >
          <title>Where each figure is</title>
          {WIRES.map((w) => (
            <g key={w.line}>
              <polyline points={w.line} />
              <circle
                cx={w.x}
                cy={w.y}
                r="3.5"
                strokeWidth="1.5"
                className="fill-background stroke-foreground"
              />
            </g>
          ))}
        </svg>
      </div>
      <Label
        at="top-[33px] left-0"
        to={page('system', 'host')}
        title={hot === null || hot === 0 ? 'Heat' : `${hot.toFixed(0)}°`}
        tone={hot !== null && hot >= 85 ? 'bad' : hot !== null && hot >= 75 ? 'warn' : undefined}
      >
        {host === null || (memory.value === null && !memory.failed)
          ? unread(asked.failed)
          : `${pct(host.cpuPct)} busy${memory.value === null ? '' : `, ${amount(memory.value.used, memory.value.total)}`}`}
      </Label>
      <Label
        at="top-[33px] right-0"
        to={{ to: '/server/$page', params: { page: 'nixos' } }}
        title={host?.uptimeSeconds == null ? 'Running' : `On for ${long(host.uptimeSeconds)}`}
      >
        {runs.value === null
          ? unread(runs.failed)
          : restart === null
            ? 'No restart is planned'
            : `Restarts at ${timeOf(restart)}`}
      </Label>
      <Disk at="top-[193px] left-0" name="System disk" pool={system} failed={disks.failed} />
      <Disk
        at="top-[193px] right-0"
        name={other?.says ?? 'Media disk'}
        pool={other}
        failed={disks.failed}
      />
    </div>
  )
}

/** "44 of 64 GB": the unit once. */
export const amount = (used: number | null, all: number | null): string => {
  const [n, unit] = bytes(used).split(' ')
  const [m, whole] = bytes(all).split(' ')
  return unit === whole
    ? `${n ?? ''} of ${m ?? ''} ${whole ?? ''}`
    : `${bytes(used)} of ${bytes(all)}`
}
const long = (secs: number): string =>
  duration(secs)
    .replace(/^(\d+)h$/, (_, n: string) => `${n} ${n === '1' ? 'hour' : 'hours'}`)
    .replace(/^(\d+)d$/, (_, n: string) => `${n} days`)

/** The next restart of the server that is on the clock. */
const nextRestart = (runs: readonly Run[] | undefined): number | null =>
  runs?.find((r) => /reboot/.test(r.id) && r.nextAt !== null)?.nextAt ?? null

function Label({
  at,
  to,
  title,
  tone,
  children,
}: {
  at: string
  to: NavigateOptions
  title: string
  tone?: 'warn' | 'bad'
  children: ReactNode
}) {
  return (
    <Link
      {...to}
      activeProps={{}}
      className={cn(
        'group absolute w-[156px] text-foreground no-underline tabular-nums hover:no-underline @max-[60rem]/page:static @max-[60rem]/page:w-auto',
        at,
      )}
    >
      <b className="flex items-center gap-2 text-[1.1875rem] leading-[1.625rem] font-bold tracking-[-0.008em] decoration-faint decoration-[1.5px] underline-offset-4 group-hover:underline">
        {tone !== undefined && <Dot state={tone} />}
        {title}
      </b>
      <span className="block text-muted-foreground text-ui">{children}</span>
    </Link>
  )
}

function Disk({
  at,
  name,
  pool,
  failed,
}: {
  failed: boolean
  at: string
  name: string
  pool: { capacityPct: number; allocBytes: number; sizeBytes: number; health: string } | undefined
}) {
  const tone =
    pool === undefined
      ? undefined
      : pool.health !== 'ONLINE'
        ? 'bad'
        : pool.capacityPct > FULL
          ? 'warn'
          : undefined
  return (
    <Label at={at} to={page('system', 'pools')} title={name} tone={tone}>
      {pool === undefined ? unread(failed) : amount(pool.allocBytes, pool.sizeBytes)}
      <Progress pct={pool?.capacityPct ?? null} tone={tone} className="mt-2.5" />
    </Label>
  )
}

/* ── its pages, a line each ───────────────────────────────────────────── */

function HowItIs() {
  const { value: verdict, failed: noVerdict } = useVerdict()
  const { value: waiting, failed: noWaiting } = useWaiting()
  const updates = waiting?.things.find((w) => w.kind === 'updates')
  const restart = waiting?.things.some((w) => w.kind === 'restart') === true
  const hour = useLastHour()
  const errors = hour.value === null ? null : sum(hour.value.levels.error)
  const { value: net, failed: noNet } = useNetwork()
  const away = net?.hops.find((h) => h.up === false)
  const n = verdict?.home.concerns.length ?? 0
  return (
    <Section title="How it is" place="server#In one line each">
      <Rows label="How it is">
        <Line
          to={{ to: '/server/$page', params: { page: 'health' } }}
          icon={Activity}
          name="Health"
          what={
            verdict === null
              ? unread(noVerdict)
              : n === 0
                ? `${num(verdict.services.length)} services watched`
                : verdict.home.concerns.map((c) => c.name).join(', ')
          }
          value={
            verdict === null ? undefined : n === 0 ? (
              <>
                <Dot state="ok" />
                Fine
              </>
            ) : (
              <>
                <Dot state={verdict.home.status === 'down' ? 'bad' : 'warn'} />
                {`${num(n)} to look at`}
              </>
            )
          }
        />
        <Line
          to={page('system', 'updates')}
          icon={ArrowDownToLine}
          name="Updates"
          what={
            waiting === null
              ? unread(noWaiting)
              : // How many is said at the right.
                (updates?.says.replace(/ and \d+ more$/, ' and more') ??
                'Everything is on its newest version')
          }
          value={
            updates?.count != null ? (
              `${num(updates.count)} ready`
            ) : restart ? (
              <>
                <RotateCw className="size-4" /> At the restart
              </>
            ) : undefined
          }
        />
        <Line
          to={{ to: '/logs' }}
          icon={ScrollText}
          name="Logs"
          what={
            hour.value === null
              ? 'Every service'
              : loudest(hour.value.sources.filter((s) => s.errors > 0).length)
          }
          value={errors === null ? undefined : `${num(errors)} in the last hour`}
        />
        <Line
          to={page('network', 'general')}
          icon={Network}
          name="Network"
          what={
            net === null
              ? unread(noNet)
              : net.line.down === null
                ? 'The line was not measured'
                : `${num(net.line.down)} Mbps down, ${num(net.line.up)} up`
          }
          value={
            net === null ? undefined : (
              <>
                <Dot state={away === undefined ? 'ok' : 'bad'} />
                {away === undefined ? 'Online' : `${away.label} does not answer`}
              </>
            )
          }
        />
      </Rows>
    </Section>
  )
}
const loudest = (n: number): string =>
  n === 0 ? 'No errors' : `Errors from ${num(n)} ${n === 1 ? 'service' : 'services'}`

function WhatItDoes() {
  const { value: ai, failed: noAi } = useGateway()
  const { value: backups, failed: noBackups } = useBackups()
  const lag = Math.max(...(backups?.pairs ?? []).map((p) => p.targetAt ?? 0).map((t) => -t))
  const now = useNow(true) ?? Date.now()
  const { value: building, failed: noBuilding } = useBuilder()
  const every = useRuns()
  const runs = every.value?.runs
  const running = runs?.filter((r) => r.state === 'running' || r.state === 'working').length
  const failed = runs?.filter((r) => r.state === 'failed' || r.state === 'restarting') ?? []
  return (
    <Section title="What it does" place="server#What runs">
      <Rows label="What it does">
        <Line
          to={page('ai', 'providers')}
          icon={Sparkles}
          name="AI"
          what={
            ai === null ? unread(noAi) : `${num(ai.callers.filter((c) => c.live).length)} ask it`
          }
          value={ai?.today == null ? undefined : `${num(ai.today.requests)} today`}
        />
        <Line
          to={page('system', 'pools')}
          icon={HardDrive}
          name="Storage"
          what={
            backups === null ? unread(noBackups) : lag === 0 ? 'A copy was never made' : 'Last copy'
          }
          value={Number.isFinite(lag) && lag !== 0 ? since(now / 1000 + lag) : undefined}
        />
        <Line
          to={{ to: '/server/$page', params: { page: 'builds' } }}
          icon={Hammer}
          name="Builds"
          what={
            building === null
              ? unread(noBuilding)
              : building.length === 0
                ? 'Nothing is building'
                : `${building.map((b) => b.app).join(', ')} ${building.length === 1 ? 'is' : 'are'} building`
          }
          value={building !== null && building.length > 0 ? <Dot state="run" /> : undefined}
        />
        <Line
          to={{ to: '/server/$page', params: { page: 'running' } }}
          icon={Layers}
          name="System"
          what={running === undefined ? unread(every.failed) : `${num(running)} running`}
          value={
            runs === undefined ? undefined : failed.length === 0 ? (
              'None failed'
            ) : (
              <>
                <Dot state="bad" />
                {`${num(failed.length)} failed`}
              </>
            )
          }
        />
      </Rows>
    </Section>
  )
}
