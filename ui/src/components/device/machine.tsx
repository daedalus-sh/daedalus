import type { ReactNode } from 'react'
import { type DevicePart, deviceParts } from '../../lib/devices'
import { bytes, cpuName, DASH, num, pct, rate, temp } from '../../lib/format'
import { Ago } from '../ago'
import { later } from '../later'
import { deviceTo } from '../shell/open'
import { TabBar } from '../tabs'
import { BarList, Trend } from '../viz'
import { Code, Details, Lines, Nothing, Wrong } from './kit'
import type { View } from './view'

const node = {
  Memory: later(() => import('../../modules/system/view/node/memory'), 'NodeMemoryView'),
  Disks: later(() => import('../../modules/system/view/node/disks'), 'NodeDisksView'),
  Build: later(() => import('../../modules/system/view/node/build'), 'NodeBuildView'),
  Firmware: later(() => import('../../modules/system/view/node/firmware'), 'NodeFirmwareView'),
  Chosen: later(() => import('../../modules/system/view/node/build'), 'ChosenParts'),
  Graphics: later(() => import('../../modules/system/view/node/graphics'), 'NodeGraphicsView'),
  Software: later(() => import('../../modules/system/view/node/software'), 'NodeSoftwareView'),
  Updates: later(() => import('../../modules/system/view/node/updates'), 'NodeUpdatesView'),
  Macos: later(() => import('../../modules/system/view/node/macos'), 'NodeMacosView'),
  Browsers: later(() => import('../../modules/system/view/node/browsers'), 'NodeBrowsersView'),
}

/** The machine itself: how it runs, what is in it, what is installed on it. */
export function Machine({ v, part }: { v: View; part: DevicePart }) {
  const { d, here } = v
  const { os, id } = d.node
  return (
    <>
      <TabBar
        tabs={deviceParts(os)}
        active={part}
        linkTo={(p) => ({ ...deviceTo(here === null ? id : null, 'machine', p), replace: true })}
      />
      {d.status === null || d.telemetry === null ? (
        <>
          <Unread v={v} />
          {part === 'hardware' && d.node.policy.hardware?.case != null && (
            <div className="mt-8">
              <node.Chosen node={d.node} />
            </div>
          )}
        </>
      ) : (
        <Part v={v} part={part} />
      )}
    </>
  )
}

const LEVEL = {
  off: 'Readings are off on this computer.',
  minimal: 'Readings are kept to the least on this computer.',
  full: 'The first reading has not arrived yet.',
} as const

function Unread({ v: { d, here } }: { v: View }) {
  return (
    <Nothing>
      {here !== null
        ? LEVEL[here.c.dashboard?.telemetry_level ?? 'full']
        : d.status === null
          ? 'It is asleep, off, or cannot reach the server. What is in it shows when it is back.'
          : 'It is connected. Its first reading comes in a few seconds.'}
    </Nothing>
  )
}

function Part({ v, part }: { v: View; part: DevicePart }) {
  const { d } = v
  const { os } = d.node
  switch (part) {
    case 'memory':
      return <node.Memory d={d} />
    case 'storage':
      return <node.Disks d={d} />
    case 'graphics':
      return <node.Graphics d={d} />
    case 'hardware':
      return (
        <Two>
          <node.Build d={d} />
          {/* A Mac says nothing of its board. */}
          {os !== 'macos' && <node.Firmware d={d} />}
        </Two>
      )
    case 'software':
      return (
        <Two>
          {os === 'macos' ? <node.Macos d={d} /> : <node.Updates d={d} />}
          <node.Software d={d} />
          <node.Browsers d={d} />
        </Two>
      )
    default:
      return <Health v={v} />
  }
}

const Two = ({ children }: { children: ReactNode }) => (
  <div className="flex flex-col [&>div+div]:border-border [&>div+div]:border-t [&>div+div]:pt-6">
    {children}
  </div>
)

/** "utun8" is how the system counts them; what it is reads better, with that under it. */
function network(name: string, laptop: boolean): { k: string; sub?: string } {
  if (/^(utun|tun|wg)\d*/.test(name)) return { k: 'Private network', sub: name }
  if (name === 'en0' && laptop) return { k: 'Wi-Fi', sub: name }
  return { k: name }
}

const ARCH: Record<string, string> = {
  aarch64: 'ARM, 64 bit',
  x86_64: 'Intel and AMD, 64 bit',
}

function Health({ v: { d } }: { v: View }) {
  const { telemetry: t, status: s, node: n } = d
  if (t === null || s === null) return null
  const mac = n.os === 'macos'
  const { cpu, battery: b } = t
  const busiest = [...t.processes].sort((x, y) => (y.cpu_pct ?? 0) - (x.cpu_pct ?? 0)).slice(0, 8)
  const down = t.services
  const rx = t.network.reduce((sum, x) => sum + (x.rx_bytes ?? 0), 0)
  const tx = t.network.reduce((sum, x) => sum + (x.tx_bytes ?? 0), 0)
  return (
    <div className="[&>section:first-child]:border-t-0 [&>section:first-child]:pt-0">
      {down.length > 0 && (
        <Details
          title={mac ? 'Jobs that fail' : 'Services that stopped'}
          place="device/machine#Services"
          note={
            t.service_count === null ? undefined : `${num(down.length)} of ${num(t.service_count)}`
          }
        >
          <Lines
            rows={down.map((x) => ({
              id: x.name,
              k: x.display ?? x.name,
              v: (
                <span className="text-danger-ink">
                  {x.state}
                  {x.exit_code !== null && `, exit ${String(x.exit_code)}`}
                </span>
              ),
              ...(x.display === null ? {} : { sub: <Code>{x.name}</Code> }),
            }))}
          />
        </Details>
      )}
      <Details
        title="Processor"
        place="device/machine#Processor"
        note={cpuName(cpu.model ?? s.cpu)}
        aside={d.cpuSpark.length > 0 ? 'The last 6 hours' : undefined}
      >
        {d.cpuSpark.length > 0 && (
          <div data-tall="">
            <Trend values={d.cpuSpark} height={88} empty="Its history has not begun yet." />
          </div>
        )}
        <Lines
          rows={[
            { k: 'Now', v: pct(cpu.usage_pct) },
            ...(cpu.load === null
              ? []
              : [
                  {
                    k: 'Load',
                    v: cpu.load.map((x) => x.toFixed(2)).join(', '),
                    sub: `Over 1, 5 and 15 minutes. ${num(cpu.threads ?? cpu.cores)} is fully busy.`,
                  },
                ]),
            {
              k: 'Cores',
              v:
                cpu.threads === cpu.cores
                  ? num(cpu.cores)
                  : `${num(cpu.cores)}, ${num(cpu.threads)} threads`,
            },
            ...(cpu.frequency_mhz === null
              ? []
              : [{ k: 'Clock', v: `${num(cpu.frequency_mhz)} MHz` }]),
            ...(cpu.temperature_c === null
              ? []
              : [{ k: 'Temperature', v: temp(cpu.temperature_c) }]),
          ]}
        />
      </Details>
      <Details
        title="Busiest"
        place="device/machine#Busiest"
        note={`${num(t.process_count)} programs run`}
      >
        {busiest.length === 0 ? (
          <Nothing>Nothing is busy.</Nothing>
        ) : (
          <>
            <BarList
              items={busiest.map((p) => ({
                label: p.name,
                value: p.cpu_pct ?? 0,
                display: `${pct(p.cpu_pct, 0)}, ${bytes(p.memory_bytes)}`,
              }))}
              tone="muted"
            />
            <p className="m-0 text-ui text-muted-foreground">
              Of one core, so more than 100% is possible.
            </p>
          </>
        )}
      </Details>
      {t.temperatures.length > 0 && (
        <Details title="Temperatures" place="device/machine#Temperatures">
          <BarList
            items={[...t.temperatures]
              .sort((x, y) => y.celsius - x.celsius)
              .map((x) => ({
                label: x.label,
                value: x.celsius,
                display: temp(x.celsius),
                tone: x.celsius >= 85 ? 'bad' : x.celsius >= 75 ? 'warn' : 'muted',
              }))}
            tone="muted"
          />
        </Details>
      )}
      {b !== null && (
        <Details
          title="Battery"
          place="device/machine#Battery"
          note={b.charging === null ? undefined : b.charging ? 'Charging' : 'On battery'}
        >
          <Lines
            rows={[
              { k: 'Charge', v: pct(b.percent, 0) },
              {
                k: 'Health',
                v: pct(b.health_pct, 0),
                sub: 'What is left of its first capacity. Below 80% it is worn.',
              },
              { k: 'Cycles', v: num(b.cycles) },
              ...(b.condition === null ? [] : [{ k: 'Condition', v: b.condition }]),
              ...(b.low_power === true ? [{ k: 'Low Power Mode', v: 'On' }] : []),
            ]}
          />
        </Details>
      )}
      <Details title="Network" place="device/machine#Network" note={`${num(t.network.length)} up`}>
        {t.network.length === 0 ? (
          <Nothing>Not connected to any network.</Nothing>
        ) : (
          <Lines
            rows={[
              ...t.network.map((x) => ({
                id: x.interface,
                ...network(x.interface, t.machine.form === 'laptop'),
                v: `${rate(x.rx_bps)} in, ${rate(x.tx_bps)} out`,
              })),
              ...(rx + tx === 0
                ? []
                : [{ k: 'Since it started', v: `${bytes(rx)} in, ${bytes(tx)} out` }]),
              { k: 'Address', code: n.lanIp },
              { k: 'Hardware address', code: n.mac },
            ]}
          />
        )}
      </Details>
      <Details title="System" place="device/machine#System" note={s.os_name}>
        <Lines
          rows={[
            { k: 'Version', v: s.os_version },
            { k: 'Kernel', v: t.os.kernel ?? DASH },
            {
              k: 'Built for',
              v: mac && s.arch === 'aarch64' ? 'Apple silicon' : (ARCH[s.arch] ?? s.arch),
            },
            { k: 'Started', v: s.booted_at === null ? DASH : <Ago at={s.booted_at} /> },

            ...(down.length > 0
              ? []
              : [
                  {
                    k: mac ? 'Jobs that fail' : 'Services that stopped',
                    v: t.service_count === null ? 'None' : `None of ${num(t.service_count)}`,
                  },
                ]),
            { k: 'Calls itself', v: s.hostname },
            { k: 'Read', v: <Ago at={t.sampled_at} /> },
          ]}
        />
      </Details>
      {t.errors.length > 0 && (
        <Details title="Not readable" place="device/machine#Not readable" note="Kept by the system">
          <ul className="m-0 flex list-none flex-col gap-1.5 p-0 text-ui text-muted-foreground">
            {t.errors.map((e) => (
              <li key={e} className="[overflow-wrap:anywhere]">
                {e.charAt(0).toUpperCase() + e.slice(1)}
              </li>
            ))}
          </ul>
        </Details>
      )}
      {s.hold_error !== null && <Wrong>{s.hold_error}</Wrong>}
    </div>
  )
}
