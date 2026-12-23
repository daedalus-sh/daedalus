import { createFileRoute, Link } from '@tanstack/react-router'
import { ChevronRight, type LucideIcon, Monitor, Server } from 'lucide-react'
import { Ago } from '../components/ago'
import { PlaceHead } from '../components/place-head'
import { DEVICE_ICON, machineTo, rootOf } from '../components/shell/open'
import { useModules } from '../components/tab-status'
import { Dot, type DotState } from '../components/viz'
import { accessoryOf } from '../lib/agent/accessory'
import { known } from '../lib/known'
import { PLACES } from '../lib/places'
import type { NodeRow } from '../lib/repo/nodes'
import { useSite } from '../lib/site-context'
import { fetchMachineNodesFn } from '../server/machines'

// Every device: the server, the computers and phones with Daedalus, and a phone's watch.

export const Route = createFileRoute('/devices')({
  loader: async () => ({ nodes: await known('machines', fetchMachineNodesFn) }),
  component: Devices,
})

const OS: Record<string, string> = {
  windows: 'Windows',
  macos: 'macOS',
  linux: 'Linux',
  ios: 'iOS',
  ipados: 'iPadOS',
}

/** Away is how a phone spends its day and asleep how a computer does: neither is a fault. */
function state(n: NodeRow): { dot: DotState; word: string } {
  if (n.connected === null) return { dot: 'off', word: 'Not known now' }
  if (n.connected) return { dot: 'ok', word: 'Connected' }
  return { dot: 'off', word: n.light ? 'Away' : 'Asleep or off' }
}

function Devices() {
  const { nodes } = Route.useLoaderData()
  const modules = useModules()
  const site = useSite()
  const server = rootOf(PLACES.find((p) => p.id === 'server') ?? (PLACES[0] as never), modules)
  return (
    <>
      <PlaceHead page="/devices" />
      <ul className="m-0 list-none p-0" aria-label="Devices">
        <Row
          icon={Server}
          to={server.to}
          name="Server"
          what={`NixOS, answers at ${site.baseDomain}`}
          dot="ok"
          word="On"
        />
        {nodes.flatMap((n) => {
          const watch = accessoryOf(n)
          const s = state(n)
          return [
            <Row
              key={n.id}
              icon={DEVICE_ICON[n.os] ?? Monitor}
              to={machineTo(n.id)}
              name={n.name}
              what={
                <>
                  {OS[n.os] ?? n.os}
                  {n.connected === false && (
                    <>
                      , last seen <Ago at={n.lastSeenAt} />
                    </>
                  )}
                </>
              }
              dot={s.dot}
              word={s.word}
            />,
            ...(watch === null
              ? []
              : [
                  <Row
                    key={watch.id}
                    icon={DEVICE_ICON.watchos ?? Monitor}
                    to={machineTo(watch.id)}
                    name={watch.name}
                    what={`watchOS, through ${n.name}`}
                  />,
                ]),
          ]
        })}
      </ul>
    </>
  )
}

function Row({
  icon: Icon,
  to,
  name,
  what,
  dot,
  word,
}: {
  icon: LucideIcon
  to: ReturnType<typeof machineTo>
  name: string
  what: React.ReactNode
  dot?: DotState
  word?: string
}) {
  return (
    <li className="border-border border-t first:border-t-0">
      <Link
        {...to}
        data-row=""
        className="-mx-3 flex min-h-14 items-center gap-3.5 rounded-lg px-3 py-2 text-foreground no-underline hover:bg-raised hover:no-underline"
      >
        <Icon className="size-6 flex-none text-muted-foreground" strokeWidth={1.75} />
        <span className="flex min-w-0 flex-1 flex-col">
          <b className="truncate text-body font-semibold">{name}</b>
          <span className="truncate text-ui text-muted-foreground">{what}</span>
        </span>
        {dot !== undefined && (
          <span className="flex flex-none items-center gap-2 text-ui text-muted-foreground">
            <Dot state={dot} />
            {word}
          </span>
        )}
        <ChevronRight className="size-4 flex-none text-faint" />
      </Link>
    </li>
  )
}
