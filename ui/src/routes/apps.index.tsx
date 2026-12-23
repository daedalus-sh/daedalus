import { createFileRoute } from '@tanstack/react-router'
import { AppsHead, AppsPage } from '../components/apps/apps-page'
import { GuardedAwait } from '../components/error'
import { type GroupId, isGroup } from '../lib/app-groups'
import { fetchModuleSwitches } from '../server/modules'
import { fetchApps } from '../server/registry'

// Every app, by what it is for.
export const Route = createFileRoute('/apps/')({
  validateSearch: (search: Record<string, unknown>): { tab?: GroupId } =>
    isGroup(search.tab) ? { tab: search.tab } : {},
  // One group or another is one read.
  loader: () => ({ list: Promise.all([fetchApps(), fetchModuleSwitches()]) }),
  component: AppsRoute,
})

function AppsRoute() {
  const { list } = Route.useLoaderData()
  const { tab } = Route.useSearch()
  // The router keeps a word it does not know in the search: a group that is none is all.
  const group = isGroup(tab) ? tab : null

  return (
    <>
      <AppsHead />

      <GuardedAwait resetKey="apps" slot="list" promise={list} fallback={<TilesSkeleton />}>
        {([data, switches]) => <AppsPage group={group} list={data} switches={switches} />}
      </GuardedAwait>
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
