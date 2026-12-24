import { createFileRoute } from '@tanstack/react-router'
import { useState } from 'react'
import { GuardedAwait } from '../components/error'
import { later } from '../components/later'
import { PlaceHead } from '../components/place-head'
import { BoardsSkeleton } from '../components/skeleton'
import { Find } from '../components/ui/find'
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
  const [q, setQ] = useState('')
  return (
    <>
      <PlaceHead
        page="/catalog"
        aside={
          <span className="flex max-rail:hidden">
            <Find label="Find something ready" value={q} onChange={setQ} />
          </span>
        }
      />
      <div className="-mt-5 mb-11 hidden max-rail:flex">
        <Find label="Find something ready" value={q} onChange={setQ} />
      </div>
      <GuardedAwait
        resetKey="catalog"
        slot="modules"
        promise={switches}
        fallback={<BoardsSkeleton spans={[12, 12]} />}
      >
        {(rows) => <CatalogPage catalog={catalog} switches={rows} q={q} />}
      </GuardedAwait>
    </>
  )
}
