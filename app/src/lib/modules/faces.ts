import { activeModules, type ModuleState } from './active'
import { type ModuleManifest, nixModulesOf, type TabSpec } from './manifest'

// The rail from the modules' own manifests (Daedalus 1.0, wave 6.6.1).
//
// Each module.json says which pages it fronts (`faces.pages`): the page's
// category, its place in that category, the probes that dot it, and whether
// the module owns the page or only joins one another module owns. The host
// exports that table (`/export/faces.json`) and the controller resolves it
// into `ModuleTabs` (agent/src/service/web/tabs.rs): per category, the pages
// in their order, with the enabled pages and the modules that front them.
//
// What a page LOOKS like stays reviewed release code: the category manifests
// under src/modules/ are the trusted views, and a declaration only selects
// one by id. A page the manifests name but no view draws is not offered
// (`missing`); nothing a manifest says reaches the browser as code.
//
// `legacyTabs` is the same answer computed the old way, from the tab lists
// and `nix` joins of src/modules/*/manifest.ts: what a server with no export
// answers (a dev server off the box). On a box Node answers with `facesTabs`,
// the controller's own resolution of the export, because the first render of
// a page runs in Node and the browser keeps the rail it drew.

export type PageState = 'on' | 'off'

/** One page of a category, in rail order. */
export type ModuleTab = {
  id: string
  state: PageState
  /** The switchable modules that front the page, sorted. Empty for the box's own pages. */
  owners: string[]
  /** The gatus endpoints that dot the page, in declared order. */
  probes: string[]
  /** The reviewed view the page selects (`GENERIC_VIEWS`); absent for a page drawn by its own. */
  view?: string
  /** A generic page's name and mark (a file under public/), from its manifest, or the ones a page its module draws declares. */
  label?: string
  logo?: string
  /** A rule on the rail before the page (a page its module draws). */
  divider?: boolean
}

/**
 * The views a manifest may select, by id: release code reviewed with this
 * build (components/modules/generic.tsx). Anything else selects nothing.
 */
export const GENERIC_VIEWS: ReadonlySet<string> = new Set(['generic'])

/** A mark the UI ships, by its file name; never a path or a URL. */
const SHIPPED_MARK = /^icon-[a-z0-9-]+\.(?:svg|png)$/

/**
 * The tab a generic page wears: plain text and a shipped mark from its
 * manifest, the shell's own look for the rest.
 */
function genericTab(page: ModuleTab): TabSpec {
  return {
    id: page.id,
    label: page.label ?? page.id,
    ...(page.logo !== undefined && SHIPPED_MARK.test(page.logo) ? { logo: `/${page.logo}` } : {}),
    ...(page.divider === true ? { dividerBefore: true } : {}),
  }
}

/** The `modules.tabs` answer: category id → its offered pages. Keys sorted. */
export type ModuleTabs = { categories: Record<string, ModuleTab[]> }

/** The answer from the UI's own tab lists — what the rail offers today. */
export function legacyTabs(
  modules: readonly ModuleManifest[],
  state: (nixModule: string) => ModuleState,
): ModuleTabs {
  const active = activeModules(modules, state)
  const categories: Record<string, ModuleTab[]> = {}
  for (const m of [...active].sort((a, b) => (a.id < b.id ? -1 : a.id > b.id ? 1 : 0))) {
    categories[m.id] = m.tabs.map((t) => ({
      id: t.id,
      state: t.off === true ? 'off' : 'on',
      owners: [...nixModulesOf(t)].sort(),
      probes: t.probe !== undefined ? [t.probe] : [...(t.probes ?? [])],
    }))
  }
  return { categories }
}

/** A trusted view's look, with what the manifests decide taken out. */
function lookOf(view: TabSpec): TabSpec {
  const { nix: _nix, probe: _probe, probes: _probes, off: _off, ...look } = view
  return look
}

/**
 * The rail's manifests from the controller's answer and the trusted views.
 *
 * Categories keep their rail order and their look (`views`); which of their
 * pages are offered, in what order, on or off, fronted by which modules and
 * dotted by which probes is the answer's. A branded tab takes the name the
 * box resolved for it (`named`, the shell's copy). A page with no trusted
 * view, and a category with none, is reported and not offered.
 */
export function composeModules(
  tabs: ModuleTabs,
  views: readonly ModuleManifest[],
  named: readonly ModuleManifest[] = [],
  drawn: (category: string, tab: string) => boolean = () => false,
): { modules: ModuleManifest[]; missing: string[] } {
  const missing: string[] = []
  const known = new Set(views.map((v) => v.id))
  for (const [category, pages] of Object.entries(tabs.categories)) {
    if (!known.has(category)) for (const p of pages) missing.push(`${category}/${p.id}`)
  }
  const modules = views.flatMap((category) => {
    const pages =
      (Object.hasOwn(tabs.categories, category.id) ? tabs.categories[category.id] : []) ?? []
    const offered = pages.flatMap((page): TabSpec[] => {
      // Older controllers can still send disabled entries during a rollout.
      if (page.state === 'off') return []
      const own = category.tabs.find((t) => t.id === page.id)
      // A page selects a reviewed view by id, or is drawn by its own: the
      // category's row, or a page its module brought that names itself.
      // A view this build does not ship is a missing binding.
      const look =
        page.view === undefined
          ? own === undefined
            ? page.label !== undefined && drawn(category.id, page.id)
              ? genericTab(page)
              : undefined
            : lookOf(own)
          : GENERIC_VIEWS.has(page.view)
            ? genericTab(page)
            : undefined
      if (look === undefined) {
        missing.push(`${category.id}/${page.id}`)
        return []
      }
      const face =
        page.view === undefined && own?.brand !== undefined
          ? brandOf(named, category.id, page.id)
          : undefined
      return [
        {
          ...look,
          ...(face ?? {}),
          ...(page.probes.length > 0 ? { probes: page.probes } : {}),
          ...(page.owners.length > 0 ? { nix: page.owners } : {}),
        },
      ]
    })
    return offered.length === 0 ? [] : [{ ...category, tabs: offered }]
  })
  return { modules, missing }
}

function brandOf(
  named: readonly ModuleManifest[],
  category: string,
  tab: string,
): Pick<TabSpec, 'label' | 'logo'> | undefined {
  const t = named.find((m) => m.id === category)?.tabs.find((x) => x.id === tab)
  return t === undefined
    ? undefined
    : { label: t.label, ...(t.logo === undefined ? {} : { logo: t.logo }) }
}

/**
 * The rail from the host's `faces.json` export, resolved as the controller
 * resolves it (agent/src/service/web/tabs.rs `resolve`): a page each owning
 * module declares, the modules that join it, ordered by category, then
 * order, then id. Node answers `modules.tabs` with it too, because the first
 * render of a page runs here and the browser keeps the rail that render
 * drew: the two must agree on the pages a module brings (6.6.2's generic
 * ones, 6.6.3's drawn ones). Anything but the table this version knows is a
 * failure, never a partial rail.
 */
export function facesTabs(exported: unknown): ModuleTabs {
  const fail = (why: string): never => {
    throw new Error(`faces.json: ${why}`)
  }
  const e = exported as { domain?: unknown; schemaVersion?: unknown; data?: unknown }
  if (typeof e !== 'object' || e === null || e.domain !== 'faces' || e.schemaVersion !== 1)
    fail('not the faces table, version 1')
  const modules = (e.data as { modules?: unknown } | undefined)?.modules
  if (typeof modules !== 'object' || modules === null) fail('no modules')
  type Page = {
    category: string
    order?: number
    probes?: string[]
    join?: boolean
    view?: string
    label?: string
    logo?: string
    divider?: boolean
    subject?: { name?: unknown; icon?: unknown }
  }
  type Mod = { kind: string; enabled: boolean; pages: Record<string, Page> }
  const defs = Object.entries(modules as Record<string, Mod>).sort(([a], [b]) =>
    a < b ? -1 : a > b ? 1 : 0,
  )
  const text = (v: unknown): string | undefined => (typeof v === 'string' ? v : undefined)
  type Owned = Omit<ModuleTab, 'id' | 'state'> & { order: number; on: boolean }
  const pages = new Map<string, Owned>()
  for (const [id, m] of defs) {
    if (typeof m !== 'object' || m === null || typeof m.pages !== 'object')
      fail(`module ${id} is malformed`)
    const core = m.kind === 'core'
    for (const [key, p] of Object.entries(m.pages)) {
      if (p.join === true) continue
      if (typeof p.order !== 'number' || p.order < 0) fail(`${id}.${key} has no order`)
      const at = `${p.category}/${key}`
      if (pages.has(at)) fail(`${at} has two owners`)
      const label = p.label ?? text(p.subject?.name)
      const logo = p.logo ?? text(p.subject?.icon)
      pages.set(at, {
        order: p.order as number,
        owners: core ? [] : [id],
        probes: [...(p.probes ?? [])],
        on: core || m.enabled === true,
        ...(p.view !== undefined ? { view: p.view } : {}),
        ...(label !== undefined ? { label } : {}),
        ...(logo !== undefined ? { logo } : {}),
        ...(p.divider === true ? { divider: true } : {}),
      })
    }
  }
  for (const [id, m] of defs)
    for (const [key, p] of Object.entries(m.pages)) {
      if (p.join !== true) continue
      const owned = pages.get(`${p.category}/${key}`)
      if (owned === undefined) continue
      if (m.kind !== 'core') owned.owners.push(id)
      owned.on ||= m.kind === 'core' || m.enabled === true
    }
  const cmp = (a: string, b: string) => (a < b ? -1 : a > b ? 1 : 0)
  const ordered = [...pages.entries()]
    .map(([at, v]) => {
      const slash = at.indexOf('/')
      return { category: at.slice(0, slash), id: at.slice(slash + 1), v }
    })
    .sort((a, b) => cmp(a.category, b.category) || a.v.order - b.v.order || cmp(a.id, b.id))
  const categories: Record<string, ModuleTab[]> = {}
  for (const { category, id, v } of ordered) {
    if (!v.on) continue
    const { order: _order, on: _on, owners, probes, ...look } = v
    const list = categories[category] ?? []
    categories[category] = list
    list.push({ id, state: 'on', owners: owners.sort(), probes, ...look })
  }
  return { categories }
}
