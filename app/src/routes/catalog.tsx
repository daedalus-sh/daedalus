import { createFileRoute } from '@tanstack/react-router'

import { ApplyBar } from '../components/apply-bar'
import { CatalogPage } from '../components/catalog/catalog'
import { GuardedAwait } from '../components/error'
import { Measure, PageHead } from '../components/page'
import { BoardsSkeleton } from '../components/skeleton'
import { known } from '../lib/known'
import { siteBarFields } from '../lib/module-switch'
import { fetchCatalog } from '../server/catalog'
import { fetchModuleSwitches } from '../server/modules'
import { fetchApplyStatus } from '../server/registry'
import { fetchSiteEdit } from '../server/site'

// The catalog (wave 6.6.6): what this box can install, what each entry needs
// and the setup it asks of the operator. The entries are the controller's read
// of the manifests (`catalog.list`); the switches are the draft's, so an entry
// shows "installed after Apply" the moment it is added, and the Apply bar is
// here as on Settings.

export const Route = createFileRoute('/catalog')({
  loader: async () => {
    const [catalog, edit, applyStatus] = await Promise.all([
      known('catalog', fetchCatalog),
      known('settings/edit', fetchSiteEdit),
      known('settings/apply', fetchApplyStatus),
    ])
    return { catalog, edit, applyStatus, switches: fetchModuleSwitches() }
  },
  component: Page,
})

function Page() {
  const { catalog, edit, applyStatus, switches } = Route.useLoaderData()
  const changed =
    edit.changes.length > 0
      ? [{ name: 'site', fields: siteBarFields(edit.changes, edit.moduleChanges) }]
      : []
  return (
    <>
      <PageHead fold title="Catalog">
        What this box can run: apps, connectors and packages, what each needs and what it asks you
        to set up. Installing and removing land with the next Apply.
      </PageHead>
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
      <ApplyBar changed={changed} initialStatus={applyStatus} />
    </>
  )
}
