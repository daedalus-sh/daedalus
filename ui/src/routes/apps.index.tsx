import { createFileRoute, Link } from '@tanstack/react-router'
import { AppsList } from '../components/apps/apps-list'
import { GuardedAwait } from '../components/error'
import { PlaceHead } from '../components/place-head'
import { RowsSkeleton } from '../components/skeleton'
import { Button } from '../components/ui/button'
import { fetchApps } from '../server/registry'

export const Route = createFileRoute('/apps/')({
  loader: () => ({ list: fetchApps() }),
  component: AppsPage,
})

function AppsPage() {
  const { list } = Route.useLoaderData()
  return (
    <>
      <PlaceHead
        page="apps:apps"
        aside={
          <Button asChild>
            <Link to="/apps/new">Add an app</Link>
          </Button>
        }
      />
      <GuardedAwait
        resetKey="apps"
        slot="list"
        promise={list}
        fallback={<RowsSkeleton count={4} />}
      >
        {(data) => <AppsList data={data} />}
      </GuardedAwait>
    </>
  )
}
