import { readFile } from 'node:fs/promises'
import { controllerInput } from '../core/bridge'
import type { Ctx } from '../core/ctx'
import { commitsSince, EMPTY_GAP, type GapOptions, versionGap } from '../lib/dashboard/github'
import { boxSources, curatedReleaseSource, type ReleaseSource } from '../lib/dashboard/image-repos'
import { imageFreshness, imageTag, imageVersion } from '../lib/dashboard/images'
import serviceFeeds from '../lib/feeds.json'
import { moduleCall } from '../lib/modules/call'
import { drawnBy } from '../lib/modules/drawn'
import { facesTabs } from '../lib/modules/faces'
import { nixModulesOf } from '../lib/modules/manifest'
import {
  inTabOrder,
  type ModuleCall,
  mergeSlices,
  type PageData,
  type PageMeta,
  pageKey,
  pagesByTab,
  pagesOn,
} from '../lib/modules/pages'
import { moduleById } from '../lib/modules/registry'
import type { ModuleLoader } from '../lib/modules/tabs'
import { releaseSources } from '../lib/release-sources'
import { type ConfigName, PUBLIC_VAR } from './env'

// The server half of the module registry: one lazy import per module's
// `data/index.ts`, keyed by the directory the glob found it in.
//
// Lazy, because each module's data tree drags its whole upstream graph with
// it — every client it dials, every decoder it needs — and one request should
// load exactly one. Under `src/host/` because the thunks resolve to modules
// that need the machine; a client chunk must never hold this map.

const LOADERS = import.meta.glob<ModuleLoader>('../modules/*/data/index.ts', { import: 'load' })

// The slices module pages feed (lib/modules/pages.ts): found by file name, so
// the engine names no module, and loaded alone, so a tab whose every part a
// page feeds never loads its category's data tree.
const PAGE_DATA = pagesByTab(import.meta.glob<PageData>('../module-pages/*/*.data.ts'), 'data')

const pathOf = (id: string) => `../modules/${id}/data/index.ts`

/**
 * What a module's server function answers with. `off` is a tab whose every
 * nix module is switched off on this box: no loader ran — the boards would
 * only say "not answering" of a service that was told not to — and the page
 * draws the switch in their place (components/modules/boards.tsx).
 */
export type ModulePayload = {
  kind: string
  data: { tab: string }
  off?: true
  /** The modules whose pages ran: the browser draws those alone (lib/modules/pages.ts `partsOf`). */
  pages?: string[]
}

/** One module, one tab, loaded with the capability set and nothing else. */
export async function loadModule(id: string, tab: string, ctx: Ctx): Promise<ModulePayload> {
  const paged = PAGE_DATA.get(pageKey(id, tab)) ?? []
  const thunk = LOADERS[pathOf(id)]
  if (paged.length === 0 && thunk === undefined) throw new Error(`no data module for ${id}`)
  const spec = moduleById(id)?.tabs.find((t) => t.id === tab)
  // A tab its module draws, with no row in the category, is fronted by the
  // modules whose pages draw it. A category row is fronted by its own `nix`
  // and by every module the host's faces export says owns or joins it, the
  // rail's own answer: a box's modules declare their joins in their manifests,
  // so the engine's rows need not name them.
  const nix =
    spec === undefined
      ? [...new Set(paged.map((p) => p.module))].sort()
      : [...new Set([...nixModulesOf(spec), ...(await frontedBy(ctx, id, tab))])]
  if (nix.length > 0 && !nix.some((n) => ctx.modules.state(n) === 'on')) {
    return { kind: id, data: { tab }, off: true }
  }
  const load = thunk === undefined ? undefined : await thunk()
  // A tab no page draws is the category's alone. One a page draws with no data
  // file is composed all the same, so that page is drawn only while its module
  // is on.
  if (paged.length === 0 && load !== undefined && drawnBy(id, tab).length === 0)
    return { kind: id, data: await load(tab, ctx) }

  // Composed: what the category still feeds, then the slice of each page
  // whose module is on. A page of a module switched off runs nothing: its
  // calls are not declared on this box, and the browser does not draw it.
  const pages = pagesOn(paged, ctx.modules.state)
  const { tab: _, ...rest } =
    load !== undefined && (load.covers?.(tab) ?? true) ? await load(tab, ctx) : { tab }
  const slices = await Promise.all(
    inTabOrder(pages, nix).map(async (p) => ({
      from: p.module,
      fields: await loadSlice(p.module, await p.load(), ctx),
    })),
  )
  // A page with a view and no data file feeds nothing, and is drawn all the
  // same while its module is on: the browser draws only the parts named here.
  const sliced = slices.map((s) => s.from)
  const viewOnly = drawnBy(id, tab).filter(
    (m) => !sliced.includes(m) && ctx.modules.state(m) === 'on',
  )
  return {
    kind: id,
    data: { ...mergeSlices([{ from: id, fields: rest }, ...slices]), tab },
    pages: [...sliced, ...viewOnly],
  }
}

/**
 * The modules the host's faces export says front one page (lib/modules/faces.ts
 * `facesTabs`), sorted. None where the box exports no table (a dev server off
 * the box) or one this build cannot read: the category's own row decides then.
 */
async function frontedBy(ctx: Ctx, category: string, tab: string): Promise<string[]> {
  try {
    const raw = await readFile(ctx.exportPath('faces.json'), 'utf8')
    const page = facesTabs(JSON.parse(raw)).categories[category]?.find((t) => t.id === tab)
    return page?.owners ?? []
  } catch {
    return []
  }
}

/**
 * One module's slice: its `load` over the module's declared calls and the
 * facts the server hands it. While the controller fills an input the slice
 * names (core/bridge.ts), the calls that input covers dial nothing and answer
 * null — every call for a single `input`, the call's own entry for a map — and
 * `meta.owns` / `meta.owned` say so, for the data file to leave what the
 * controller fills.
 */
export async function loadSlice(module: string, data: PageData, ctx: Ctx): Promise<object> {
  const inputs =
    data.input === undefined
      ? []
      : typeof data.input === 'string'
        ? [data.input]
        : Object.values(data.input)
  const owned = inputs.length > 0 && inputs.every((i) => controllerInput(i))
  const held = (name: string) =>
    typeof data.input === 'string'
      ? owned
      : data.input?.[name] !== undefined && controllerInput(data.input[name])
  const call: ModuleCall = (name, args) =>
    held(name) ? Promise.resolve(null) : moduleCall(ctx, module, name, args)
  return data.load(call, pageMeta(ctx, owned))
}

const SERVICE_SOURCES: Record<string, ReleaseSource> = releaseSources(serviceFeeds)

function pageMeta(ctx: Ctx, owned: boolean): PageMeta {
  return {
    owned,
    owns: (input) => controllerInput(input),
    enabled: (module) => ctx.modules.state(module) === 'on',
    base: (app) => ctx.hosts.base(app),
    imageTag,
    imageVersion,
    freshness: imageFreshness,
    env: (name) => {
      if (!PUBLIC_VAR.test(name))
        throw new Error(`a page reads only *_VERSION and *_REV, not ${name}`)
      // A module's own variable needs no row (host/env.ts `makeEnv`).
      return ctx.env(name as ConfigName) || null
    },
    gap: async (source, version, opts) => {
      const feed = source.includes('/') ? { repo: source } : feedSource(source)
      const options: GapOptions = { ...feed.opts }
      if (opts?.tag !== undefined) options.tag = new RegExp(opts.tag)
      if (opts?.sameMajor !== undefined) options.sameMajor = opts.sameMajor
      if (opts?.notesWhenUnknown !== undefined) options.notesWhenUnknown = opts.notesWhenUnknown
      return versionGap(feed.repo, version, options)
    },
    commits: async (source, rev, branch) => {
      const feed: ReleaseSource = source.includes('/') ? { repo: source } : feedSource(source)
      return commitsSince(feed.repo, rev, branch ?? feed.branch)
    },
    emptyGap: EMPTY_GAP,
  }
}

/**
 * A release feed by id: a category module's own, then the services' table, then
 * the bindings the box's modules declare beside themselves. Unknown is a page's
 * mistake.
 */
function feedSource(id: string): ReleaseSource {
  const feed = curatedReleaseSource(id) ?? SERVICE_SOURCES[id] ?? boxSources()[id]
  if (feed === undefined || feed === null) throw new Error(`no release feed ${id}`)
  return feed
}
