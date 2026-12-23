import { createFileRoute } from '@tanstack/react-router'
import { Roles } from '../components/device/roles'
import { GuardedAwait } from '../components/error'
import { PlaceHead } from '../components/place-head'
import { BoardsSkeleton } from '../components/skeleton'
import { fetchModuleSwitches } from '../server/modules'
import { fetchMachinesFn } from '../server/nodes'
import { fetchPlacement } from '../server/placement'

// What each device does for the others.

export const Route = createFileRoute('/devices/roles')({
  loader: () => ({
    roles: Promise.all([
      fetchPlacement(),
      fetchModuleSwitches(),
      // Only for what a computer last said it was asked.
      fetchMachinesFn().catch(() => null),
    ]),
  }),
  component: () => (
    <>
      <PlaceHead page="/devices/roles" />
      <GuardedAwait
        resetKey="/devices/roles"
        promise={Route.useLoaderData().roles}
        fallback={<BoardsSkeleton spans={[12, 12]} />}
      >
        {([placement, switches, machines]) => (
          <Roles placement={placement} switches={switches} machines={machines} />
        )}
      </GuardedAwait>
    </>
  ),
})
