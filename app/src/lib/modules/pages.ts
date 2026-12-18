// A module's own page (D19, wave 6.6.3): the view of a tab, written beside
// its module in `<module>/page/` and gathered into `src/module-pages/<id>/`
// before the build (scripts/module-pages.mjs).
//
// The view of one tab is the file `<category>.<tab>.page.tsx` at the top of
// the page folder, whose default export draws the tab from the same payload
// the category's loader answers with. Anything else in the folder is the
// page's own helpers. A page imports the shell as `@daedalus/ui/...`.
//
// Which tabs a module page draws is read from file names alone, so the shell
// knows it without loading a page, and a box whose modules bring no page
// builds with an empty set.

/** Where a page's view was found: the module it lives with, and the tab it draws. */
export type PageFile = { module: string; category: string; tab: string }

const PAGE = /^(?:.*\/)?module-pages\/([a-z0-9-]+)\/([a-z0-9-]+)\.([a-z0-9-]+)\.page\.tsx$/

/** The module, category and tab a gathered page file names, or null for a helper. */
export function pageFile(path: string): PageFile | null {
  const m = PAGE.exec(path)
  if (m === null) return null
  const [, module = '', category = '', tab = ''] = m
  return { module, category, tab }
}

/** `<category>/<tab>`, the key a page is found by. */
export const pageKey = (category: string, tab: string) => `${category}/${tab}`

/**
 * The page files by tab, refusing two modules that draw the same tab: the
 * build has one view per tab, never a choice made by file order.
 */
export function pagesByTab<T>(files: Record<string, T>): Map<string, PageFile & { load: T }> {
  const out = new Map<string, PageFile & { load: T }>()
  for (const [path, load] of Object.entries(files)) {
    const file = pageFile(path)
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
