import { createFileRoute } from '@tanstack/react-router'
import { AppsHead, AppsPage } from '../components/apps/apps-page'
import { GuardedAwait } from '../components/error'
import { later } from '../components/later'
import { PlaceHead } from '../components/place-head'
import { BoardsSkeleton } from '../components/skeleton'
import { type GroupId, isGroup } from '../lib/app-groups'
import { fetchBuilderTab } from '../server/builds'
import { fetchModuleSwitches } from '../server/modules'
import { fetchApps, fetchImagesTab, fetchPackagesTab } from '../server/registry'

const WAIT = <BoardsSkeleton spans={[6, 6, 12]} />
const ImagesView = later(() => import('../components/registries'), 'ImagesView', WAIT)
const PackagesView = later(() => import('../components/registries'), 'PackagesView', WAIT)
const BuilderView = later(() => import('../components/apps/builder'), 'BuilderView', WAIT)

// Every app, by what it is for, and three pages of Server › Builds that share this address: what the
// server builds, and the two registries it builds from. Each asks for its own data alone.
const BUILDS = ['images', 'packages', 'builder'] as const

type Tab = (typeof BUILDS)[number] | GroupId
const isTab = (v: unknown): v is Tab => isGroup(v) || BUILDS.some((b) => b === v)

export const Route = createFileRoute('/apps/')({
  validateSearch: (search: Record<string, unknown>): { tab?: Tab } =>
    isTab(search.tab) ? { tab: search.tab } : {},
  loaderDeps: ({ search }) => ({
    // One group or another is one read.
    tab: BUILDS.find((b) => b === search.tab) ?? ('apps' as const),
  }),
  loader: ({ deps }) => ({
    tab: deps.tab,
    list: deps.tab === 'apps' ? Promise.all([fetchApps(), fetchModuleSwitches()]) : null,
    images: deps.tab === 'images' ? fetchImagesTab() : null,
    packages: deps.tab === 'packages' ? fetchPackagesTab() : null,
    builder: deps.tab === 'builder' ? fetchBuilderTab() : null,
  }),
  component: AppsRoute,
})

function AppsRoute() {
  const { tab, list, images, packages, builder } = Route.useLoaderData()
  const asked = Route.useSearch().tab
  const group = isGroup(asked) ? asked : null

  return (
    <>
      {tab === 'apps' ? <AppsHead /> : <PlaceHead page={`apps:${tab}`} />}

      {list !== null && (
        <GuardedAwait resetKey={tab} slot="list" promise={list} fallback={<TilesSkeleton />}>
          {([data, switches]) => <AppsPage group={group} list={data} switches={switches} />}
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

/** The shape of the page before its apps are known. */
function TilesSkeleton() {
  return (
    <div
      aria-hidden="true"
      className="grid grid-cols-4 gap-x-5 gap-y-3.5 pt-24 @max-[56rem]/page:grid-cols-3 @max-[40rem]/page:grid-cols-2"
    >
      {Array.from({ length: 8 }, (_, i) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: they are all the same.
        <span key={i} className="mb-11 aspect-16/10 rounded-xl bg-raised" />
      ))}
    </div>
  )
}
