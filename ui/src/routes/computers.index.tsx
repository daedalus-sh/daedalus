import { createFileRoute } from '@tanstack/react-router'
import { Devices } from '../components/device/all'
import { nodesKey } from '../lib/devices'
import { known } from '../lib/known'
import { fetchMachineNodesFn } from '../server/machines'
import { fetchMachinesFn } from '../server/nodes'

// Every device: the server, the computers and phones with Daedalus, and a phone's watch.

export const Route = createFileRoute('/computers/')({
  loader: async () => ({
    // Asked of every computer, so it comes after the page.
    machines: fetchMachinesFn(),
    nodes: await known('machines', fetchMachineNodesFn, nodesKey),
  }),
  component: () => {
    const { nodes, machines } = Route.useLoaderData()
    return <Devices nodes={nodes} machines={machines} />
  },
})
