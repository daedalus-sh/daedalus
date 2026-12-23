import { type ReactNode, useState } from 'react'
import { accessoryOf, WATCH_NAME_DEFAULT } from '../../lib/agent/accessory'
import { type DeviceFacts, deviceFactsFrom } from '../../lib/agent/light'
import type { AccessorySystemData } from '../../lib/dashboard/accessory-system'
import type { NodeSystemData } from '../../lib/dashboard/node-system'
import type { DeviceTab } from '../../lib/devices'
import { bytes, DASH, pct } from '../../lib/format'
import type { NodeRow } from '../../lib/repo/nodes'
import { saveAccessoryNameFn } from '../../server/nodes'
import { Ago } from '../ago'
import { later } from '../later'
import { deviceTo } from '../shell/open'
import { useAction } from '../use-action'
import { Progress, Section } from '../viz'
import { Access } from './access'
import { Code, Field, Group, Lines, Nothing, OpenRow, Setting } from './kit'
import { DevicePhoto } from './photo'
import { type PolicyEditor, usePolicyEditor } from './policy'
import { EndAccess } from './settings-here'

const NodeIosView = later(() => import('../../modules/system/view/node/ios'), 'NodeIosView')
const WatchReleases = later(() => import('../../modules/system/view/node/watch'), 'WatchReleases')

// A phone, a tablet or a watch. It is connected only while its app is open, so away is its usual
// state: its page is what it last said, with the time it said it.

/** The facts of the live report, over what the server kept of the last one. */
export function factsOf(d: NodeSystemData): DeviceFacts | null {
  return (
    deviceFactsFrom(
      { status: d.status, telemetry: d.telemetry, model: null, agent_version: d.node.agentVersion },
      d.node.device,
      d.telemetry?.sampled_at ?? d.node.lastSeenAt,
    ) ?? d.node.device
  )
}

export function LevelRow({
  name,
  value,
  share,
}: {
  name: string
  value: string
  share: number | null
}) {
  return (
    <li className="grid min-h-12 grid-cols-[115px_minmax(60px,1fr)_auto] items-center gap-x-4 border-border border-t py-2 first:border-t-0 max-rail:grid-cols-[minmax(0,1fr)_auto] max-rail:gap-y-1.5">
      <b className="text-body font-semibold">{name}</b>
      <Progress
        pct={share}
        tone={share !== null && share >= 90 && name === 'Storage' ? 'bad' : undefined}
        className="max-rail:order-4 max-rail:col-span-2"
      />
      <span className="text-right text-body text-muted-foreground tabular-nums">{value}</span>
    </li>
  )
}

export function Levels({
  battery,
  storage,
  live = false,
}: {
  battery: DeviceFacts['battery']
  storage: DeviceFacts['storage']
  /** Read on the phone itself. */
  live?: boolean
}) {
  const total = storage?.totalBytes ?? null
  const free = storage?.freeBytes ?? null
  return (
    <Section title={live ? 'Right now' : 'When last read'} place="device/overview#Right now">
      <ul className="m-0 list-none p-0">
        <LevelRow
          name="Battery"
          value={
            battery?.percent == null
              ? 'Not said'
              : `${pct(battery.percent, 0)}${battery.charging === true ? ', charging' : ''}`
          }
          share={battery?.percent ?? null}
        />
        <LevelRow
          name="Storage"
          value={
            total === null
              ? 'Not said'
              : `${free === null ? '' : `${bytes(free)} free of `}${bytes(total)}`
          }
          share={total === null || free === null ? null : ((total - free) / total) * 100}
        />
      </ul>
    </Section>
  )
}

export const Columns = ({ children }: { children: ReactNode }) => (
  <div className="grid gap-x-14 gap-y-11 @min-[48rem]/page:grid-cols-2">{children}</div>
)

export const systemOf = (os: string) => (os === 'ipados' ? 'iPadOS' : 'iOS')

/** A phone or tablet, as the server knows it. */
export function LightPage({ d, tab }: { d: NodeSystemData; tab: DeviceTab }) {
  const n = d.node
  if (tab === 'settings') return <LightSettings n={n} />
  if (tab === 'software') return <NodeIosView d={d} />
  const f = factsOf(d)
  if (f === null)
    return (
      <Nothing>It has said nothing of itself yet. It does the first time its app is open.</Nothing>
    )
  const watch = accessoryOf(n)
  return (
    <div className="flex flex-col gap-11">
      <Columns>
        <Levels battery={f.battery} storage={f.storage} />
        <Section title="About it" place="device/overview#About it">
          <Lines
            rows={[
              { k: 'Model', v: f.model ?? DASH },
              { k: systemOf(n.os), v: f.osVersion ?? DASH },
              { k: 'Memory', v: bytes(f.memoryBytes) },
              { k: 'Daedalus', v: f.appVersion ?? n.agentVersion },
              { k: 'Last read', v: <Ago at={f.at} /> },
            ]}
          />
        </Section>
      </Columns>
      {watch !== null && (
        <Section title="With it" place="device/overview#With it">
          <ul className="m-0 list-none p-0">
            <WatchRow to={deviceTo(watch.id)} name={watch.name} battery={watch.facts.battery} />
          </ul>
        </Section>
      )}
    </div>
  )
}

function WatchRow({
  to,
  name,
  battery,
}: {
  to: ReturnType<typeof deviceTo>
  name: string
  battery: DeviceFacts['battery']
}) {
  return (
    <OpenRow
      to={to}
      face={<DevicePhoto os="watchos" className="size-10" />}
      name={name}
      {...(battery?.percent == null ? {} : { side: pct(battery.percent, 0) })}
    />
  )
}

function LightSettings({ n }: { n: NodeRow }) {
  const ed = usePolicyEditor(n)
  return (
    <div className="max-w-[46rem]">
      {/* A paired one is called what it was called when it was added. */}
      {n.paired === true ? (
        <Access node={n.id} name={n.name} />
      ) : (
        <>
          <Called ed={ed} n={n} />
          <EndAccess n={n} />
        </>
      )}
      <Group title="Connection to home" place="device/settings#Connection to home">
        <Lines
          rows={[
            {
              k: 'Let in',
              v: (
                <>
                  <Ago at={n.approvedAt} />
                  {n.approvedBy !== null && `, by ${n.approvedBy}`}
                </>
              ),
            },
            { k: 'On the network', v: <Code copy>{n.lanIp}</Code> },
            { k: 'Its id', v: <Code copy>{n.id}</Code> },
            { k: 'Its key', v: <Code copy>{n.fingerprint}</Code> },
          ]}
        />
      </Group>
    </div>
  )
}

function Called({ ed, n }: { ed: PolicyEditor; n: NodeRow }) {
  return (
    <Group title="Name" place="device/settings#Name">
      <Setting
        name="Called"
        what={`Empty means ${n.hostname}.`}
        wide
        {...(ed.error === null ? {} : { wrong: ed.error })}
      >
        <Field
          label="Called"
          value={ed.name}
          placeholder={n.hostname}
          maxLength={40}
          disabled={ed.busy}
          onChange={ed.setName}
          onDone={ed.saveName}
        />
      </Setting>
    </Group>
  )
}

/** A phone's watch: one page, with what its phone says of it. */
export function WatchPage({ d }: { d: AccessorySystemData }) {
  const a = d.accessory
  return (
    <div className="flex flex-col gap-11">
      <Columns>
        <Levels battery={a.battery} storage={a.storage} />
        <Section title="About it" place="device/overview#About it">
          <Lines
            rows={[
              { k: 'Model', v: a.model ?? DASH },
              {
                k: 'watchOS',
                v: `${a.osVersion ?? DASH}${a.osBuild === null ? '' : ` (${a.osBuild})`}`,
              },
              { k: 'Calls itself', v: a.name ?? DASH },
              { k: 'Last read', v: <Ago at={a.at} /> },
            ]}
          />
        </Section>
      </Columns>
      <Section title="Through its iPhone" place="device/overview#Through its iPhone">
        <ul className="m-0 list-none p-0">
          <OpenRow
            to={deviceTo(d.phone.id)}
            face={<DevicePhoto os={d.phone.os} className="size-10" />}
            name={d.phone.name}
            sub="A watch has no connection of its own: its phone speaks for it"
          />
        </ul>
      </Section>
      <WatchReleases d={d} />
      {d.phone.paired !== true && <WatchName d={d} />}
    </div>
  )
}

function WatchName({ d }: { d: AccessorySystemData }) {
  const { run, busy, error } = useAction()
  const reported = d.accessory.name?.trim() || WATCH_NAME_DEFAULT
  const set = accessoryOf(d.phone)?.given ?? ''
  const [name, setName] = useState(set)
  const save = () => {
    const to = name.trim()
    if (to !== set) run(() => saveAccessoryNameFn({ data: { id: d.id, name: to } }))
  }
  return (
    <div className="max-w-[46rem]">
      <Group title="Name" place="device/overview#Name">
        <Setting
          name="Called"
          what={`Empty means ${reported}.`}
          wide
          {...(error === null ? {} : { wrong: error })}
        >
          <Field
            label="Called"
            value={name}
            placeholder={reported}
            maxLength={40}
            disabled={busy}
            onChange={setName}
            onDone={save}
          />
        </Setting>
      </Group>
    </div>
  )
}
