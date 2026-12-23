import { createFileRoute, Link } from '@tanstack/react-router'
import { AppsList } from '../components/apps/apps-list'
import { GuardedAwait } from '../components/error'
import { later } from '../components/later'
import { PlaceHead } from '../components/place-head'
import { BoardsSkeleton, RowsSkeleton } from '../components/skeleton'
import { Button } from '../components/ui/button'
import { fetchBuilderTab } from '../server/builds'
import { fetchApps, fetchImagesTab, fetchPackagesTab } from '../server/registry'

const WAIT = <BoardsSkeleton spans={[6, 6, 12]} />
const ImagesView = later(() => import('../components/registries'), 'ImagesView', WAIT)
const PackagesView = later(() => import('../components/registries'), 'PackagesView', WAIT)
const BuilderView = later(() => import('../components/apps/builder'), 'BuilderView', WAIT)

// Our own apps, and three pages of Server › Builds that share this address: what the server builds,
// and the two registries it builds from. Each asks for its own data alone.
const TABS = ['apps', 'images', 'packages', 'builder'] as const

type Tab = (typeof TABS)[number]

export const Route = createFileRoute('/apps/')({
  validateSearch: (search: Record<string, unknown>): { tab?: Tab } => ({
    tab: TABS.includes(search.tab as Tab) ? (search.tab as Tab) : undefined,
  }),
  loaderDeps: ({ search }) => ({ tab: search.tab ?? ('apps' as const) }),
  loader: ({ deps }) => ({
    tab: deps.tab,
    list: deps.tab === 'apps' ? fetchApps() : null,
    images: deps.tab === 'images' ? fetchImagesTab() : null,
    packages: deps.tab === 'packages' ? fetchPackagesTab() : null,
    builder: deps.tab === 'builder' ? fetchBuilderTab() : null,
  }),
  component: AppsPage,
})

function AppsPage() {
  const { tab, list, images, packages, builder } = Route.useLoaderData()

  return (
    <>
      <PlaceHead
        page={`apps:${tab}`}
        aside={
          tab === 'apps' ? (
            <Button asChild>
              <Link to="/apps/new">Add an app</Link>
            </Button>
          ) : undefined
        }
      />

      {list !== null && (
        <GuardedAwait
          resetKey={tab}
          slot="list"
          promise={list}
          fallback={<RowsSkeleton count={4} />}
        >
          {(data) => <AppsList data={data} />}
        </GuardedAwait>
      )}

      {images !== null && (
        <GuardedAwait
          resetKey={tab}
          slot="images"
          promise={images}
          fallback={<BoardsSkeleton spans={[8, 4, 8, 4]} />}
        >
          {(data) => <ImagesView d={data} />}
        </GuardedAwait>
      )}

      {packages !== null && (
        <GuardedAwait
          resetKey={tab}
          slot="packages"
          promise={packages}
          fallback={<BoardsSkeleton spans={[6, 6, 12]} />}
        >
          {(data) => <PackagesView d={data} />}
        </GuardedAwait>
      )}

      {builder !== null && (
        <GuardedAwait
          resetKey={tab}
          slot="builder"
          promise={builder}
          fallback={<BoardsSkeleton spans={[12, 8, 4, 12, 6, 6, 12]} />}
        >
          {(data) => <BuilderView d={data} />}
        </GuardedAwait>
      )}
    </>
  )
}
