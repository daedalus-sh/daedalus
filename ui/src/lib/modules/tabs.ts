import type { ReactNode } from 'react'
import type { ModuleManifest } from './manifest'
import type { PageOption } from './pages'

// The per-tab contract between what the controller answers and what a module
// draws. A module's `data/index.ts` declares one map, `D`, of tab id → that
// tab's data; its `view/index.tsx` exports `views`, a record of the same keys.
// The keys come from the manifest's `as const` tab list, so a tab declared
// without a view is a compile error in the module that forgot it, rather than
// a default case that quietly renders the wrong page.

/** The tab ids of a manifest declared `as const`. */
type TabId<M extends ModuleManifest> = M['tabs'][number]['id']

/** What a module's tabs answer with: one shape per tab id. */
export type TabDataMap<M extends ModuleManifest> = { [K in TabId<M>]: object }

/** What one boards request answers: the tab it resolved to, and that tab's data. */
export type TabPayload<M extends ModuleManifest, D extends TabDataMap<M>> = {
  [K in TabId<M>]: { tab: K } & D[K]
}[TabId<M>]

/** One view per tab, each typed to exactly the payload the controller answers. */
export type TabViews<M extends ModuleManifest, D extends TabDataMap<M>> = {
  [K in TabId<M>]: (props: { data: { tab: K } & D[K] }) => ReactNode
}

/**
 * The views record, checked against the manifest. Identity at runtime; the
 * point is the constraint, which makes a missing tab a compile error at the
 * one call site that names both.
 *
 * `pages` names the tabs a module draws with its own page instead
 * (lib/modules/pages.ts, D19): those are left out of the record, and only
 * those. components/modules/boards.tsx finds their views by file name.
 */
export function defineViews<
  const M extends ModuleManifest,
  D extends TabDataMap<M>,
  const P extends TabId<M> = never,
>(
  _manifest: M,
  views: Omit<TabViews<M, D>, P>,
  _pages: readonly P[] = [],
): Omit<TabViews<M, D>, P> {
  return views
}

/**
 * A tab view that switches between services, with the switch's options. The
 * boards draw the switch (components/modules/boards.tsx) and hand the view the
 * option selected; a module page offering the same option takes it over, so a
 * service moves out to its module's page without the switch changing.
 */
export function withOptions<D>(
  view: (props: { data: D; option?: string }) => ReactNode,
  options: readonly PageOption<D>[],
): ((props: { data: D; option?: string }) => ReactNode) & { options: readonly PageOption<D>[] } {
  return Object.assign(view, { options })
}
