import { createFileRoute } from '@tanstack/react-router'
import { Manage } from '../components/device/manage'
import { GuardedAwait } from '../components/error'
import { PlaceHead } from '../components/place-head'
import { BoardsSkeleton } from '../components/skeleton'
import { fetchMachinesFn } from '../server/nodes'

// Who may come in, and how a new device does.

export const Route = createFileRoute('/devices/manage')({
  loader: () => ({ machines: fetchMachinesFn() }),
  component: () => (
    <>
      <PlaceHead page="/devices/manage" />
      <GuardedAwait
        resetKey="/devices/manage"
        promise={Route.useLoaderData().machines}
        fallback={<BoardsSkeleton spans={[6, 6, 12]} />}
      >
        {(d) => <Manage d={d} />}
      </GuardedAwait>
    </>
  ),
})
