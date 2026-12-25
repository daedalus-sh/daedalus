import { createFileRoute } from '@tanstack/react-router'
import { Manage } from '../components/device/manage'
import { ManageWaiting } from '../components/device/waiting'
import { GuardedAwait } from '../components/error'
import { PlaceHead } from '../components/place-head'
import { fetchMachinesFn } from '../server/nodes'

// Who may come in, and how a new device does.

export const Route = createFileRoute('/computers/manage')({
  // The app of a computer that asks to be let in, by that computer's name.
  validateSearch: (s: Record<string, unknown>): { app?: string } =>
    typeof s.app === 'string' && s.app !== '' ? { app: s.app.slice(0, 64) } : {},
  loader: () => ({ machines: fetchMachinesFn() }),
  component: function ManagePage() {
    const { app } = Route.useSearch()
    return (
      <>
        <PlaceHead page="/computers/manage" />
        <GuardedAwait
          resetKey="/computers/manage"
          promise={Route.useLoaderData().machines}
          fallback={<ManageWaiting />}
        >
          {(d) => <Manage d={d} app={app ?? null} />}
        </GuardedAwait>
      </>
    )
  },
})
