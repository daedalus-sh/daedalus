import type { VersionGap } from '../dashboard/github'
import type { ImageFreshness } from '../dashboard/images'

// A module's own page (D19, wave 6.6.3): its part of a tab, written beside
// its module in `<module>/page/` and gathered into `src/module-pages/<id>/`
// before the build (scripts/module-pages.mjs).
//
// Per tab, a page folder holds the view `<category>.<tab>.page.tsx`, whose
// default export draws the module's section of the tab, and optionally its
// data `<category>.<tab>.data.ts`, whose `load` makes the section's fields
// from the module's declared calls (`fleet.daedalus.calls`) and the facts the
// server hands it (`PageMeta`). The server binds the module and runs `load`
// (host/modules.ts); a data file imports nothing but its own folder and
// types, so it needs no server code and names no client. Anything else in
// the folder is the page's own helpers. A page imports the shell as
// `@daedalus/ui/...`.
//
// A tab several modules feed is composed: each data file answers its slice,
// merged flat into one payload (a key two slices answer is refused), the
// category's own loader adds what no page feeds yet, and the boards draw the
// category's remaining view and then each module's section, in the order the
// tab lists its nix modules.
//
// Which tabs a module page draws, and which it feeds, is read from file names
// alone, so the shell knows it without loading a page, and a box whose
// modules bring no page builds with an empty set.

/** Where a page file was found: the module it lives with, and the tab it serves. */
export type PageFile = { module: string; category: string; tab: string }

/** The two files a page has per tab: its view, and optionally its data. */
export type PageKind = 'page' | 'data'

/** One of the module's declared calls, the module already bound: null when the service did not answer. */
export type ModuleCall = (call: string, inputs?: Record<string, string>) => Promise<unknown>

/** What a data file is handed beside its calls: the facts no service call gives. */
export type PageMeta = {
  /** The controller fills this tab's `input`: every call answers null without dialling. */
  owned: boolean
  /** The service's base URL on this box, as the loaders before the move had it (`ctx.hosts.base`). */
  base(app: string): string
  /** The tag the container's pin names. */
  imageTag(container: string): Promise<string | null>
  /** How far the container's running image is behind its pin's repository. */
  freshness(container: string): Promise<ImageFreshness | null>
  /** A version the box exports (`*_VERSION` alone: a page's payload reaches the browser). */
  env(name: string): string | null
  /** The gap from `version` to a forge repo (`owner/name`) or a release feed id; `tag` is a regex source. */
  gap(source: string, version: string | null, opts?: { tag?: string }): Promise<VersionGap>
  /** The gap that says nothing, for a tab whose controller fills it. */
  emptyGap: VersionGap
}

/** A data file's `load`: its slice of the tab's payload. */
export type PageLoad = (call: ModuleCall, meta: PageMeta) => Promise<object>

/**
 * What a data file exports. `input` names the controller input the slice is
 * (core/bridge.ts): while the controller fills it, `load` gets calls that
 * dial nothing and `meta.owned`.
 */
export type PageData = { load: PageLoad; input?: string }

const FILE: Record<PageKind, RegExp> = {
  page: /^(?:.*\/)?module-pages\/([a-z0-9-]+)\/([a-z0-9-]+)\.([a-z0-9-]+)\.page\.tsx$/,
  data: /^(?:.*\/)?module-pages\/([a-z0-9-]+)\/([a-z0-9-]+)\.([a-z0-9-]+)\.data\.ts$/,
}

/** The module, category and tab a gathered file names, or null for a helper. */
export function pageFile(path: string, kind: PageKind = 'page'): PageFile | null {
  const m = FILE[kind].exec(path)
  if (m === null) return null
  const [, module = '', category = '', tab = ''] = m
  return { module, category, tab }
}

/** `<category>/<tab>`, the key a page is found by. */
export const pageKey = (category: string, tab: string) => `${category}/${tab}`

/** The page files of one kind by tab: every module that serves the tab, in file order. */
export function pagesByTab<T>(
  files: Record<string, T>,
  kind: PageKind = 'page',
): Map<string, (PageFile & { load: T })[]> {
  const out = new Map<string, (PageFile & { load: T })[]>()
  for (const [path, load] of Object.entries(files)) {
    const file = pageFile(path, kind)
    if (file === null) continue
    const key = pageKey(file.category, file.tab)
    out.set(key, [...(out.get(key) ?? []), { ...file, load }])
  }
  return out
}

/** A tab's pages in the order the tab lists its nix modules; one it does not list goes last. */
export function inTabOrder<P extends PageFile>(
  pages: readonly P[],
  modules: readonly string[],
): P[] {
  const at = (m: string) => {
    const i = modules.indexOf(m)
    return i === -1 ? modules.length : i
  }
  return [...pages].sort((a, b) => at(a.module) - at(b.module) || a.module.localeCompare(b.module))
}

/** The slices of one tab as one payload: a key two slices answer is a mistake, never an overwrite. */
export function mergeSlices(
  slices: readonly { from: string; fields: object }[],
): Record<string, unknown> {
  const out: Record<string, unknown> = {}
  const owner = new Map<string, string>()
  for (const { from, fields } of slices) {
    for (const [key, value] of Object.entries(fields)) {
      const other = owner.get(key)
      if (other !== undefined) throw new Error(`${from} and ${other} both answer \`${key}\``)
      owner.set(key, from)
      out[key] = value
    }
  }
  return out
}
