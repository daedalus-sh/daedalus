import { createFileRoute, notFound, redirect } from '@tanstack/react-router'
import type { ReactNode } from 'react'
import { Nothing } from '../components/device/kit'
import { WatchPage } from '../components/device/light'
import { Frame, FromServer } from '../components/device/page'
import { Parts, Waiting } from '../components/device/waiting'
import { GuardedAwait } from '../components/error'
import { PlaceHead } from '../components/place-head'
import { useLiveValue } from '../components/poll'
import { deviceOf } from '../components/shell/open'
import { ownNow } from '../components/this-computer/own'
import { isAccessoryId, parseMachineId } from '../lib/agent/accessory'
import type { AccessorySystemData } from '../lib/dashboard/accessory-system'
import type { NodeClaudeData } from '../lib/dashboard/node-claude'
import type { NodeSystemData } from '../lib/dashboard/node-system'
import {
  type DevicePart,
  type DeviceTab,
  devicePart,
  deviceSearch,
  deviceTab,
  nodesKey,
  reportOf,
} from '../lib/devices'
import { since } from '../lib/format'
import { known } from '../lib/known'
import { fetchNodeClaudeFn } from '../server/claude'
import { fetchAccessorySystemFn, fetchMachineNodesFn, fetchNodeSystemFn } from '../server/machines'

// One device, as the server knows it. The one the app runs on has its own address, /this-computer.

const LIVE_MS = 10_000

export const Route = createFileRoute('/computers/$id')({
  validateSearch: deviceSearch,
  loaderDeps: ({ search }) => search,
  loader: async ({ params: { id }, deps }) => {
    const kind = parseMachineId(id)
    if (kind === null || kind.kind === 'box') throw notFound()
    if (id === ownNow()?.id) throw redirect({ to: '/this-computer', search: deps })
    const device = deviceOf(await known('machines', fetchMachineNodesFn, nodesKey), id)
    if (device === null) throw notFound()
    const { name, os } = device
    const tab = deviceTab(os, false, deps.tab)
    const part = devicePart(os, deps.part)
    const asked = reportOf(id, os, tab, part)
    return {
      name,
      os,
      tab,
      part,
      watch: isAccessoryId(id) ? fetchAccessorySystemFn({ data: { id, releases: true } }) : null,
      device: isAccessoryId(id)
        ? null
        : Promise.all([
            fetchNodeSystemFn({ data: asked }),
            tab === 'overview' || tab === 'work'
              ? fetchNodeClaudeFn({ data: { id } }).catch(() => null)
              : null,
          ]),
    }
  },
  component: DevicePage,
  notFoundComponent: () => (
    <PlaceHead page="/computers" sub="Not here any more">
      It was removed, or its address has a mistake in it.
    </PlaceHead>
  ),
})

function DevicePage() {
  const { name, os, tab, part, watch, device } = Route.useLoaderData()
  const { id } = Route.useParams()
  const { santree } = Route.useSearch()
  const at = { kind: 'device' as const, id, name, os, tab }
  const wait = (
    <Frame at={at} state={null}>
      <Waiting id={id} os={os} tab={tab} part={part} />
    </Frame>
  )
  const failed = (failure: ReactNode) => (
    <Frame at={at} state={{ dot: 'off', words: 'Not known right now' }}>
      {tab === 'machine' && <Parts id={id} os={os} part={part} />}
      {failure}
    </Frame>
  )
  // What each page of it asks for differs, so each is remembered on its own.
  const key = `${id}/${tab}/${tab === 'machine' ? part : ''}`
  if (watch !== null)
    return (
      <GuardedAwait resetKey={key} slot="watch" promise={watch} fallback={wait} failed={failed}>
        {(d) =>
          d === null ? (
            <Gone />
          ) : (
            <Frame
              at={{ ...at, name: d.name }}
              state={{ dot: 'off', words: `Last heard ${since(agoOf(d))}` }}
              facts={[`Through ${d.phone.name}`]}
              photo={{ model: d.accessory.model }}
            >
              <WatchPage d={d} />
            </Frame>
          )
        }
      </GuardedAwait>
    )
  if (device === null) return null
  return (
    <GuardedAwait resetKey={key} slot="device" promise={device} fallback={wait} failed={failed}>
      {([d, claude]) =>
        d === null ? (
          <Gone />
        ) : (
          <Live d={d} claude={claude} tab={tab} part={part} askSantree={santree === 'on'} />
        )
      }
    </GuardedAwait>
  )
}

const agoOf = (d: AccessorySystemData) => (Date.now() - Date.parse(d.accessory.at)) / 1000

const Gone = () => (
  <Nothing>This phone or computer is not here any more. It may have been forgotten.</Nothing>
)

function Live({
  d,
  claude,
  ...shown
}: {
  d: NodeSystemData
  claude: NodeClaudeData | null
  tab: DeviceTab
  part: DevicePart
  askSantree: boolean
}) {
  const { node } = d
  const now = useLiveValue(
    d,
    () => fetchNodeSystemFn({ data: reportOf(node.id, node.os, shown.tab, shown.part) }),
    LIVE_MS,
    (x) => x.node.connected === true,
  )
  return <FromServer d={now} claude={claude} {...shown} />
}
