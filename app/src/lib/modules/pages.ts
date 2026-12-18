// A module's own page (D19, wave 6.6.3): the view of a tab, written beside
// its module in `<module>/page/` and gathered into `src/module-pages/<id>/`
// before the build (scripts/module-pages.mjs).
//
// The view of one tab is the file `<category>.<tab>.page.tsx` at the top of
// the page folder, whose default export draws the tab. Its data is either the
// category loader's payload, as before the move, or, when the folder holds
// `<category>.<tab>.data.ts`, what that file's `load` makes of the module's
// declared calls (`fleet.daedalus.calls`): the server binds the module and
// hands `load` the call (host/modules.ts), and `load` reshapes the answers
// into the tab's fields. A data file imports nothing but its own folder, so
// it needs no server code and names no client. Anything else in the folder
// is the page's own helpers. A page imports the shell as `@daedalus/ui/...`.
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

/** A data file's `load`: the tab's fields, from the module's declared calls. */
export type PageLoad = (call: ModuleCall) => Promise<object>

/**
 * What a data file exports. `load` answers the tab's fields; when they hold a
 * `version`, the server adds its `gap` from the module's release feed.
 * `input` names the controller input the tab is (core/bridge.ts): while the
 * controller fills it, `load` gets calls that dial nothing.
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

/**
 * The page files of one kind by tab, refusing two modules that serve the same
 * tab: the build has one view and one data per tab, never a choice made by
 * file order.
 */
export function pagesByTab<T>(
  files: Record<string, T>,
  kind: PageKind = 'page',
): Map<string, PageFile & { load: T }> {
  const out = new Map<string, PageFile & { load: T }>()
  for (const [path, load] of Object.entries(files)) {
    const file = pageFile(path, kind)
    if (file === null) continue
    const key = pageKey(file.category, file.tab)
    const other = out.get(key)
    if (other !== undefined) {
      throw new Error(`tab ${key} is drawn by two module pages: ${other.module} and ${file.module}`)
    }
    out.set(key, { ...file, load })
  }
  return out
}
