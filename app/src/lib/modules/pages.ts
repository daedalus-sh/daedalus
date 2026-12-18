import type { CommitGap, VersionGap } from '../dashboard/github'
import type { ImageFreshness, RunningVersion } from '../dashboard/images'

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

/** How a slice reads a version gap beyond the source: the feed's own options ride along. */
export type PageGapOptions = {
  /** A regex source: tag → version. */
  tag?: string
  /** Keep only releases on the running major. */
  sameMajor?: boolean
  /** Show the newest releases even when what is running cannot be named. */
  notesWhenUnknown?: boolean
}

/** What a data file is handed beside its calls: the facts no service call gives. */
export type PageMeta = {
  /** The controller fills every input this slice names: every call answers null without dialling. */
  owned: boolean
  /** Whether the controller fills one input this slice names (core/bridge.ts). */
  owns(input: string): boolean
  /** Whether a nix module is switched on on this box. */
  enabled(module: string): boolean
  /** The service's base URL on this box, as the loaders before the move had it (`ctx.hosts.base`). */
  base(app: string): string
  /** The tag the container's pin names. */
  imageTag(container: string): Promise<string | null>
  /** What the container's image says it runs (its OCI labels). */
  imageVersion(container: string): Promise<RunningVersion>
  /** How far the container's running image is behind its pin's repository. */
  freshness(container: string): Promise<ImageFreshness | null>
  /**
   * A version or pinned commit the box exports: `*_VERSION` and `*_REV` alone,
   * because a page's payload reaches the browser.
   */
  env(name: string): string | null
  /** The gap from `version` to a forge repo (`owner/name`) or a release feed id, with the feed's own options. */
  gap(source: string, version: string | null, opts?: PageGapOptions): Promise<VersionGap>
  /** The commits from `rev` to the head of a feed's branch, or of `owner/name` (`branch`, default master). */
  commits(source: string, rev: string | null, branch?: string): Promise<CommitGap>
  /** The gap that says nothing, for a slice whose controller fills it. */
  emptyGap: VersionGap
}

/** A data file's `load`: its slice of the tab's payload. */
export type PageLoad = (call: ModuleCall, meta: PageMeta) => Promise<object>

/**
 * What a data file exports. `input` names the controller input the slice is
 * (core/bridge.ts), or, for a slice that holds several, each call's input by
 * call name. While the controller fills an input, the calls it covers answer
 * null without dialling; `meta.owns` and `meta.owned` say which.
 */
export type PageData = { load: PageLoad; input?: string | Readonly<Record<string, string>> }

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

/**
 * The slices of one tab as one payload, in the tab's module order. Two plain
 * objects under one key merge when their keys are disjoint (each slice adds
 * its own services to a shared table), two arrays join in order (each adds
 * its rows); anything else two slices answer is a mistake, never an overwrite.
 */
export function mergeSlices(
  slices: readonly { from: string; fields: object }[],
): Record<string, unknown> {
  const out: Record<string, unknown> = {}
  const owner = new Map<string, string>()
  for (const { from, fields } of slices) merge(out, fields, from, owner, '')
  return out
}

const isPlain = (v: unknown): v is Record<string, unknown> =>
  typeof v === 'object' && v !== null && !Array.isArray(v)

function merge(
  into: Record<string, unknown>,
  fields: object,
  from: string,
  owner: Map<string, string>,
  at: string,
) {
  for (const [key, value] of Object.entries(fields)) {
    const path = at === '' ? key : `${at}.${key}`
    const held = into[key]
    if (!Object.hasOwn(into, key)) {
      owner.set(path, from)
      into[key] = isPlain(value) || Array.isArray(value) ? structuredClone(value) : value
    } else if (isPlain(held) && isPlain(value)) {
      merge(held, value, from, owner, path)
    } else if (Array.isArray(held) && Array.isArray(value)) {
      into[key] = [...held, ...value]
    } else {
      throw new Error(`${from} and ${ownerOf(owner, path)} both answer \`${path}\``)
    }
  }
}

/** Who wrote a key: itself, or the nearest table it arrived in. */
function ownerOf(owner: Map<string, string>, path: string): string {
  for (let p = path; p !== ''; p = p.includes('.') ? p.slice(0, p.lastIndexOf('.')) : '') {
    const who = owner.get(p)
    if (who !== undefined) return who
  }
  return '?'
}
