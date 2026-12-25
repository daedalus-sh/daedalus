import { createFileRoute } from '@tanstack/react-router'
import { GuardedAwait } from '../components/error'
import { PlaceHead } from '../components/place-head'
import { Tools, ToolsWaiting } from '../components/tools'
import { fetchTools, fetchToolsUpdateStatus } from '../server/tools'

// The home's list of tools, and how each stands on every computer.

export const Route = createFileRoute('/computers/tools')({
  loader: () => ({
    tools: Promise.all([fetchTools(), fetchToolsUpdateStatus()]).then(([page, status]) => ({
      page,
      status,
    })),
  }),
  component: function ToolsPage() {
    return (
      <>
        <PlaceHead page="/computers/tools" />
        <GuardedAwait
          resetKey="/computers/tools"
          promise={Route.useLoaderData().tools}
          fallback={<ToolsWaiting />}
        >
          {(d) => <Tools d={d} />}
        </GuardedAwait>
      </>
    )
  },
})
