import type { ComponentType } from 'react'

// A module's own page (D19, wave 6.6.3): its part of a tab, written beside
// its module in `<module>/page/` and gathered into `src/module-pages/<id>/`
// before the build (scripts/module-pages.mjs).
//
// Per tab, a page folder holds the view `<category>.<tab>.page.tsx`, whose
// default export draws the module's section of the tab. Anything else in the
// folder is the page's own helpers, the type of its data among them. What a
// page draws is the controller's answer: a catalog module's slice is written
// in agent/src/service/web/boards/pages.rs, a host module declares its own
// (`fleet.daedalus.calls.<module>.tabs`). A page imports the shell as
// `@daedalus/ui/...`.
//
// A tab several modules feed is one payload, their slices merged flat; the
// boards draw the category's remaining view and then each module's section,
// in the order the tab lists its nix modules.
//
// Which tabs a module page draws is read from file names
// alone, so the shell knows it without loading a page, and a box whose
// modules bring no page builds with an empty set.

/**
 * One service a page offers on a tab drawn one service at a time. The boards
 * put every option of the tab's pages on one switch, in module order, and
 * draw the page that owns the selected one with `option` set to its value.
 * `dot` is its health from the payload (null: could not be read); `shown`
 * hides it on a box where it is not there.
 */
export type PageOption<D = never> = {
  value: string
  label: string
  dot?(data: D): boolean | null
  shown?(data: D): boolean
}

/**
 * What a page's view file exports: the view, and the options it offers if it
 * shares a switch. A page that offers none on a switch tab may name the options
 * it belongs `beside`: another module's service it is a section of (its MCP
 * server, its exporter), drawn only while one of those is selected. Without
 * `beside` it is drawn under every option.
 */
export type PageView = {
  default: ComponentType<{ data: unknown; option?: string }>
  options?: readonly PageOption<unknown>[]
  beside?: readonly string[]
}

/** Where a page file was found: the module it lives with, and the tab it serves. */
export type PageFile = { module: string; category: string; tab: string }

const FILE = /^(?:.*\/)?module-pages\/([a-z0-9-]+)\/([a-z0-9-]+)\.([a-z0-9-]+)\.page\.tsx$/

/** The module, category and tab a gathered file names, or null for a helper. */
export function pageFile(path: string): PageFile | null {
  const m = FILE.exec(path)
  if (m === null) return null
  const [, module = '', category = '', tab = ''] = m
  return { module, category, tab }
}

/** `<category>/<tab>`, the key a page is found by. */
export const pageKey = (category: string, tab: string) => `${category}/${tab}`

/** The page files by tab: every module that serves the tab, in file order. */
export function pagesByTab<T>(files: Record<string, T>): Map<string, (PageFile & { load: T })[]> {
  const out = new Map<string, (PageFile & { load: T })[]>()
  for (const [path, load] of Object.entries(files)) {
    const file = pageFile(path)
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

/**
 * One part of a paged tab: the category's remaining view or a module's page,
 * with the options it offers. The category's part `yields`: an option a page
 * also offers is the page's, in the place the category gave it, so a service
 * moves out to its module without the switch changing.
 */
export type TabPart<V> = {
  module: string
  View: V
  options?: readonly PageOption<unknown>[]
  /** Drawn only while one of these options is selected (`PageView.beside`). */
  beside?: readonly string[]
  yields?: boolean
}

/**
 * The parts a payload draws: the category's own, and the pages whose slices
 * the server ran (`ModulePayload.pages`). A page of a module switched off is
 * not drawn; with no list every part is.
 */
export function partsOf<V>(
  parts: readonly TabPart<V>[],
  pages: readonly string[] | undefined,
): TabPart<V>[] {
  if (pages === undefined) return [...parts]
  return parts.filter((p) => p.yields === true || pages.includes(p.module))
}

/**
 * Which part a switch tab draws. The options of every part make the one
 * switch: a yielding part's first, in its order, then the rest in part order;
 * those `shown` hides are left out. The selected value picks its part (the
 * first option when the selection is gone, e.g. a module switched off). Parts
 * that offer no options are drawn beside it: always, or, for one that names
 * the options it is `beside`, while one of those is selected. Null when no part
 * offers an option: the tab is stacked sections, not a switch.
 */
export function switchOf<V>(
  parts: readonly TabPart<V>[],
  data: unknown,
  selected: string | undefined,
): {
  options: { value: string; label: string; dot: boolean | null | undefined }[]
  current: { part: TabPart<V>; option: string } | null
  always: TabPart<V>[]
} | null {
  if (!parts.some((p) => (p.options?.length ?? 0) > 0)) return null
  type Offer = { part: TabPart<V>; o: PageOption<unknown> }
  const owned = new Map<string, Offer>()
  for (const part of parts) {
    if (part.yields) continue
    for (const o of part.options ?? []) {
      const had = owned.get(o.value)
      if (had !== undefined)
        throw new Error(`option ${o.value} is offered by ${had.part.module} and ${part.module}`)
      owned.set(o.value, { part, o })
    }
  }
  const ordered: Offer[] = []
  for (const part of parts.filter((p) => p.yields)) {
    for (const o of part.options ?? []) {
      const page = owned.get(o.value)
      ordered.push(page ?? { part, o })
      owned.delete(o.value)
    }
  }
  ordered.push(...owned.values())
  const offered = ordered.filter(({ o }) => o.shown?.(data) ?? true)
  const pick = offered.find(({ o }) => o.value === selected) ?? offered[0]
  return {
    options: offered.map(({ o }) => ({ value: o.value, label: o.label, dot: o.dot?.(data) })),
    current: pick === undefined ? null : { part: pick.part, option: pick.o.value },
    always: parts.filter(
      (p) =>
        (p.options?.length ?? 0) === 0 &&
        (p.beside === undefined || (pick !== undefined && p.beside.includes(pick.o.value))),
    ),
  }
}
