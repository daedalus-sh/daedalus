import { createFileRoute, notFound } from '@tanstack/react-router'
import { useEffect, useState } from 'react'
import { Own } from '../components/device/page'
import { usePoll } from '../components/poll'
import { deviceOf } from '../components/shell/open'
import { readOwn } from '../components/this-computer/own'
import { hasOwnPage } from '../lib/client/device'
import { devicePart, deviceSearch, deviceTab, nodesKey, reportOf } from '../lib/devices'
import { known } from '../lib/known'
import { fetchNodeClaudeFn } from '../server/claude'
import { fetchMachineNodesFn, fetchNodeSystemFn } from '../server/machines'

// The device the app runs on: a page as the others, read from the device itself, so it stands
// without the server. What the server adds is laid in when it answers.

/** Its own name is known at once; the one given to it, only if the server is quick. */
const NAME_MS = 300
const LIVE_MS = 30_000

export const Route = createFileRoute('/this-computer')({
  validateSearch: deviceSearch,
  loaderDeps: ({ search }) => search,
  loader: async ({ deps }) => {
    const own = hasOwnPage ? await readOwn() : null
    if (own === null) throw notFound()
    const { id, os } = own
    const named =
      id === null || !own.letIn
        ? null
        : await Promise.race([
            known('machines', fetchMachineNodesFn, nodesKey).then(
              (nodes) => deviceOf(nodes, id),
              () => null,
            ),
            new Promise<null>((done) => setTimeout(() => done(null), NAME_MS)),
          ])
    return {
      id: own.letIn ? id : null,
      name: named?.name ?? own.name,
      os,
      tab: deviceTab(os, true, deps.tab),
      part: devicePart(os, deps.part),
    }
  },
  component: OwnPage,
})

/** The last answer for `key`: nothing until one comes, and never an error. */
function useServer<T>(key: string | null, ask: () => Promise<T | null>): T | null {
  const [said, setSaid] = useState<{ key: string; value: T } | null>(null)
  const read = async () => {
    if (key === null) return
    const value = await ask().catch(() => null)
    if (value !== null) setSaid({ key, value })
  }
  // biome-ignore lint/correctness/useExhaustiveDependencies: `key` says what is asked.
  useEffect(() => {
    void read()
  }, [key])
  usePoll(read, LIVE_MS, key !== null)
  return said !== null && said.key.split('/')[0] === key?.split('/')[0] ? said.value : null
}

function OwnPage() {
  const { id, name, os, tab, part } = Route.useLoaderData()
  const { santree } = Route.useSearch()
  const server = useServer(
    id === null ? null : `${id}/${tab === 'machine' || tab === 'software' ? `${tab}/${part}` : ''}`,
    () => fetchNodeSystemFn({ data: reportOf(id ?? '', os, tab, part) }),
  )
  const claude = useServer(id === null || (tab !== 'overview' && tab !== 'work') ? null : id, () =>
    fetchNodeClaudeFn({ data: { id: id ?? '' } }),
  )
  return (
    <Own
      name={name}
      os={os}
      tab={tab}
      part={part}
      askSantree={santree === 'on'}
      server={server}
      claude={claude}
    />
  )
}
