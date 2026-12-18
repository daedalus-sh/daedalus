import type { ReactNode } from 'react'
import type { Ctx } from '../../core/ctx'
import type { ModuleManifest } from './manifest'
import type { PageOption } from './pages'

// The per-tab contract a module's two halves agree on.
//
// A module's `data/index.ts` builds its loader with `defineLoader`, handing a
// record with one entry per tab id; its `view/index.tsx` exports `views`, a
// record of the same keys. The keys come from the manifest's `as const` tab
// list, so a tab declared without a loader, or a loader without a view, is a
// compile error in the module that forgot it, rather than a default case that
// quietly renders the wrong page.
//
// The two records are typed against ONE map, `D`, of tab id → that tab's
// data. The data half declares it and the view half imports it with `import
// type`, which `verbatimModuleSyntax` erases, so a browser chunk never learns
// the data module's path (host/boundary.test.ts holds that line).

/** The tab ids of a manifest declared `as const`. */
type TabId<M extends ModuleManifest> = M['tabs'][number]['id']

/** What a module's tabs answer with: one shape per tab id. */
export type TabDataMap<M extends ModuleManifest> = { [K in TabId<M>]: object }

/** One loader per tab. Each receives the capability set and nothing else. */
export type TabLoaders<M extends ModuleManifest, D extends TabDataMap<M>> = {
  [K in TabId<M>]: (ctx: Ctx) => Promise<D[K]>
}

/** What one boards request answers: the tab it resolved to, and that tab's data. */
export type TabPayload<M extends ModuleManifest, D extends TabDataMap<M>> = {
  [K in TabId<M>]: { tab: K } & D[K]
}[TabId<M>]

/** One view per tab, each typed to exactly the payload its loader produces. */
export type TabViews<M extends ModuleManifest, D extends TabDataMap<M>> = {
  [K in TabId<M>]: (props: { data: { tab: K } & D[K] }) => ReactNode
}

/**
 * The loader a module exports as `load` — what the registry calls. `covers`
 * says whether it still feeds a tab: one whose every part a module page
 * feeds (lib/modules/pages.ts) is not, and is never asked.
 */
export type ModuleLoader = ((tab: string, ctx: Ctx) => Promise<{ tab: string }>) & {
  covers?: (tab: string) => boolean
}

/**
 * A module's loader, from its manifest and one loader per tab.
 *
 * Resolves an unknown tab to the first one rather than failing: the URL is
 * where the tab lives, and a bookmark from before a rename must still open
 * the module.
 *
 * `pages` names the tabs whose every part module pages feed
 * (lib/modules/pages.ts, D19): those are left out of the record, and the
 * registry never asks for them (`covers`). A tab a page feeds only in part
 * keeps its loader, which answers what no page does yet.
 */
export function defineLoader<
  const M extends ModuleManifest,
  D extends TabDataMap<M>,
  const P extends TabId<M> = never,
>(
  manifest: M,
  loaders: Omit<TabLoaders<M, D>, P>,
  _pages: readonly P[] = [],
): ((tab: string, ctx: Ctx) => Promise<TabPayload<M, D>>) & { covers: (tab: string) => boolean } {
  const records: Partial<Record<string, (ctx: Ctx) => Promise<object>>> = loaders
  const resolve = (tab: string) =>
    manifest.tabs.some((t) => t.id === tab) ? tab : (manifest.tabs[0]?.id ?? '')
  const load = async (tab: string, ctx: Ctx) => {
    const id = resolve(tab)
    const one = records[id]
    if (one === undefined) throw new Error(`module ${manifest.id} has no loader for tab ${id}`)
    return { tab: id, ...(await one(ctx)) } as TabPayload<M, D>
  }
  return Object.assign(load, { covers: (tab: string) => records[resolve(tab)] !== undefined })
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
