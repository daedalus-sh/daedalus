import { createFileRoute } from '@tanstack/react-router'
import { GuardedAwait } from '../components/error'
import { later } from '../components/later'
import { PlaceHead } from '../components/place-head'
import { BoardsSkeleton } from '../components/skeleton'
import { known } from '../lib/known'
import { fetchCatalog } from '../server/catalog'
import { fetchModuleSwitches } from '../server/modules'

const CatalogPage = later(
  () => import('../components/catalog/catalog'),
  'CatalogPage',
  <BoardsSkeleton spans={[6, 6, 12]} />,
)

// What this server can have: an app you made, or something ready (`catalog.list`). What is added or
// removed waits in the changes and lands when they are applied.

export const Route = createFileRoute('/catalog')({
  loader: async () => {
    const catalog = await known('catalog', fetchCatalog)
    return { catalog, switches: fetchModuleSwitches() }
  },
  component: Page,
})

function Page() {
  const { catalog, switches } = Route.useLoaderData()
  return (
    <>
      <PlaceHead page="/catalog" />
      <GuardedAwait
        resetKey="catalog"
        slot="modules"
        promise={switches}
        fallback={<BoardsSkeleton spans={[12, 12]} />}
      >
        {(rows) => <CatalogPage catalog={catalog} switches={rows} />}
      </GuardedAwait>
    </>
  )
}
