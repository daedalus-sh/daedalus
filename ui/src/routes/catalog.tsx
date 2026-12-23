import { createFileRoute } from '@tanstack/react-router'
import { GuardedAwait } from '../components/error'
import { later } from '../components/later'
import { Measure } from '../components/page'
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

// The catalog (wave 6.6.6): what this box can install, what each entry needs
// and the setup it asks of the operator. The entries are the controller's read
// of the manifests (`catalog.list`); the switches are the draft's, so an entry
// shows "installed after Apply" the moment it is added, and the Apply bar is
// here as on Settings.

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
      <Measure className="flex flex-col gap-5 pb-24">
        <GuardedAwait
          resetKey="catalog"
          slot="modules"
          promise={switches}
          fallback={<BoardsSkeleton spans={[12, 12]} />}
        >
          {(rows) => <CatalogPage catalog={catalog} switches={rows} />}
        </GuardedAwait>
      </Measure>
    </>
  )
}
