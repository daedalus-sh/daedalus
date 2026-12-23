import { createFileRoute, notFound, redirect } from '@tanstack/react-router'
import type { ReactNode } from 'react'
import { BoardsPlaceholder } from '../components/category-nav'
import { GuardedAwait } from '../components/error'
import { ModuleBoards, NO_OPTION } from '../components/modules/boards'
import { GenericModulePage } from '../components/modules/generic'
import { ServerPage } from '../components/parts'
import { PlaceHead } from '../components/place-head'
import { known } from '../lib/known'
import { drawnBy } from '../lib/modules/drawn'
import { moduleById, resolveModuleTab } from '../lib/modules/registry'
import { placeOf, servicesOf } from '../lib/places'
import { fetchModuleBoards, fetchModulePage } from '../server/modules'

// One page per module, and a tab per subject inside it.
//
// The split is by *subject*, not by service: someone opening Media wants to
// know what is playing and what is downloading, and does not care that those
// two facts come from six containers.
//
// The URL segment is still `/c/<id>` — the modules were categories before
// they were directories, and every bookmark and rail link says `c`.
//
// ── nothing here blocks the navigation ────────────────────────────────────
//
// The loader returns the boards as an UNAWAITED promise. That is the whole design: the page frame — title, lede,
// sub-tabs — comes from the module's manifest and is on screen the instant
// you click, while the boards stream in behind their own skeleton.
//
// The router still caches a resolved loader result for `defaultStaleTime`, so
// coming back to a page you just left renders complete, with no skeleton
// flash — the placeholders appear only when something is actually being
// fetched.

/**
 * A row of AI's picker: a computer's id or `box`, and a provider kind after a
 * colon, as one computer may run more than one model server. What this drops, a
 * link that sends it silently does nothing.
 */
const MACHINE = /^(?:[0-9a-f]{16}|box)(?::[a-z][a-z0-9-]{0,31})?$/

export const Route = createFileRoute('/c/$category')({
  // In the URL, so it survives a refresh and can be linked.
  validateSearch: (search: Record<string, unknown>): { tab?: string; machine?: string } => ({
    tab: typeof search.tab === 'string' ? search.tab : undefined,
    machine:
      typeof search.machine === 'string' && MACHINE.test(search.machine)
        ? search.machine
        : undefined,
  }),
  loaderDeps: ({ search }) => ({ tab: search.tab }),
  loader: async ({ params, deps, parentMatchPromise }) => {
    const spec = moduleById(params.category)
    // An unknown module is a 404, not an empty page: the rail cannot produce
    // one, so anything else got here by hand-editing the URL.
    if (spec === undefined) throw notFound()

    // A page the manifests add with the generic view (6.6.2): the category's
    // own tabs do not list it, so the controller says which module fronts
    // it and what that module is. Remembered like the frame's other reads.
    const asked = deps.tab
    // A page its module draws is not generic either: its module names it,
    // and its tab resolves like the category's own (registry.ts).
    const unknown =
      asked !== undefined &&
      !spec.tabs.some((t) => t.id === asked) &&
      drawnBy(spec.id, asked).length === 0
    // One the server has and this app cannot draw: the not-found page says which of them is old.
    if (unknown && (await parentMatchPromise).loaderData?.missing.includes(`${spec.id}/${asked}`))
      throw notFound()
    const generic = unknown
      ? await known(`page:${spec.id}/${asked}`, () =>
          fetchModulePage({ data: { category: spec.id, page: asked } }),
        )
      : null
    const tab =
      generic !== null && asked !== undefined ? asked : resolveModuleTab(spec.id, deps.tab)
    // What a service shows is on the service's own page.
    if (placeOf(`${spec.id}/${tab}`)[0].id === 'apps') {
      const modules = (await parentMatchPromise).loaderData?.modules ?? []
      const of = servicesOf(modules).find((s) => s.page === `${spec.id}/${tab}`)
      if (of === undefined) throw notFound()
      throw redirect({ to: '/services/$id', params: { id: of.id }, replace: true })
    }
    return {
      spec,
      tab,
      boards: generic === null ? fetchModuleBoards({ data: { module: spec.id, tab } }) : null,
      generic,
    }
  },
  component: CategoryPage,
})

function CategoryPage() {
  const { spec, tab, boards, generic } = Route.useLoaderData()
  // Switching page clears a caught failure; staying put does not.
  const placeholder = <BoardsPlaceholder spec={spec} tab={tab} />
  return (
    <Framed page={`${spec.id}/${tab}`}>
      {generic !== null && <GenericModulePage page={generic} />}
      {boards !== null && (
        <GuardedAwait
          resetKey={`${spec.id}/${tab}`}
          slot="boards"
          promise={boards}
          fallback={placeholder}
        >
          {(payload) => (
            // Its services have pages of their own; here is what it says of all of them.
            <ModuleBoards payload={payload} option={NO_OPTION} fallback={placeholder} />
          )}
        </GuardedAwait>
      )}
    </Framed>
  )
}

/** The page and its head; in the Server place it ends in its Parts and logs. */
function Framed({ page, children }: { page: string; children: ReactNode }) {
  if (placeOf(page)[0].id === 'server') return <ServerPage page={page}>{children}</ServerPage>
  return (
    <>
      <PlaceHead page={page} />
      {children}
    </>
  )
}
