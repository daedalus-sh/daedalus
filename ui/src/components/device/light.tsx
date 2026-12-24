import { type ReactNode, useState } from 'react'
import { accessoryOf, WATCH_NAME_DEFAULT, watchSays, watchSilent } from '../../lib/agent/accessory'
import { type DeviceFacts, deviceFactsFrom } from '../../lib/agent/light'
import type { AccessorySystemData } from '../../lib/dashboard/accessory-system'
import type { NodeSystemData } from '../../lib/dashboard/node-system'
import type { DeviceTab } from '../../lib/devices'
import { bytes, DASH, pct, release } from '../../lib/format'
import { appleModel } from '../../lib/hardware/apple'
import type { NodeRow } from '../../lib/repo/nodes'
import { saveAccessoryNameFn } from '../../server/nodes'
import { Ago } from '../ago'
import { Build } from '../hardware/build'
import { lightPieces } from '../hardware/node-pieces'
import { useParts } from '../hardware/use-parts'
import { later } from '../later'
import { deviceTo } from '../shell/open'
import { useAction } from '../use-action'
import { Section } from '../viz'
import { Access } from './access'
import { Field, Group, Lines, Nothing, OpenRow, Setting } from './kit'
import { Level, LevelList } from './level'
import { DevicePhoto } from './photo'
import { type PolicyEditor, usePolicyEditor } from './policy'
import { EndAccess, Forget } from './settings-here'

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
  const share = total === null || free === null ? null : ((total - free) / total) * 100
  return (
    <Section title={live ? 'Right now' : 'When last read'} place="device/overview#Right now">
      <LevelList>
        <Level
          name="Battery"
          value={
            battery?.percent == null
              ? 'Not said'
              : `${pct(battery.percent, 0)}${battery.charging === true ? ', charging' : ''}`
          }
          share={battery?.percent ?? null}
        />
        <Level
          name="Storage"
          value={
            total === null
              ? 'Not said'
              : `${free === null ? '' : `${bytes(free)} free of `}${bytes(total)}`
          }
          share={share}
          low={share !== null && share >= 90}
        />
      </LevelList>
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
              { k: 'Model', v: f.model === null ? DASH : appleModel(f.model) },
              { k: systemOf(n.os), v: f.osVersion ?? DASH },
              { k: 'Daedalus', v: release(f.appVersion ?? n.agentVersion) },
              { k: 'Last read', v: <Ago at={f.at} /> },
            ]}
          />
        </Section>
      </Columns>
      <BuiltOf
        n={n}
        model={f.model}
        memory={f.memoryBytes}
        storage={f.storage?.totalBytes ?? null}
      />
      {watch !== null && (
        <Section title="With it" place="device/overview#With it">
          <ul className="m-0 list-none p-0">
            <WatchRow to={deviceTo(watch.id)} name={watch.name} says={watchSays(watch.facts)} />
          </ul>
        </Section>
      )}
    </div>
  )
}

/** A phone, a tablet or a watch, and what is in it. */
export function BuiltOf({
  n,
  ...of
}: {
  n: NodeRow
  model: string | null
  memory: number | null
  storage: number | null
}) {
  const parts = useParts()
  return (
    <Section title="What it is built of" place="device/overview#What it is built of">
      <Build of={lightPieces(parts, n, of)} />
    </Section>
  )
}

function WatchRow({
  to,
  name,
  says,
}: {
  to: ReturnType<typeof deviceTo>
  name: string
  says: string | null
}) {
  return (
    <OpenRow
      to={to}
      face={<DevicePhoto os="watchos" className="size-10" />}
      name={name}
      {...(says === null ? {} : { side: says })}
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
      ) : n.state !== 'approved' ? (
        <Forget n={n} />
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
              k: 'Joined',
              v: (
                <>
                  <Ago at={n.approvedAt} />
                  {n.approvedBy !== null && `, by ${n.approvedBy}`}
                </>
              ),
            },
            { k: 'On the network', code: n.lanIp },
            { k: 'Its id', code: n.id },
            { k: 'Its key', code: n.fingerprint },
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
        wrong={ed.wrong('displayName')}
      >
        <Field
          label="Called"
          value={ed.name}
          saved={n.policy.displayName ?? ''}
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
      {watchSilent(a) && (
        <Nothing>
          It has sent nothing for a while. Open Daedalus on the watch to hear from it.
        </Nothing>
      )}
      <Columns>
        <Levels battery={a.battery} storage={a.storage} />
        <Section title="About it" place="device/overview#About it">
          <Lines
            rows={[
              { k: 'Model', v: a.model === null ? DASH : appleModel(a.model) },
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
      <BuiltOf
        n={{ ...d.phone, os: 'watchos', name: d.name, policy: {} }}
        model={a.model}
        memory={null}
        storage={a.storage?.totalBytes ?? null}
      />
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
            saved={set}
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
