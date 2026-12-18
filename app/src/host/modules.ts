import { controllerInput } from '../core/bridge'
import type { Ctx } from '../core/ctx'
import { commitsSince, EMPTY_GAP, type GapOptions, versionGap } from '../lib/dashboard/github'
import { curatedReleaseSource, type ReleaseSource } from '../lib/dashboard/image-repos'
import { imageFreshness, imageTag, imageVersion } from '../lib/dashboard/images'
import serviceFeeds from '../lib/feeds.json'
import { moduleCall } from '../lib/modules/call'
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
import type { ConfigName } from './env'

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
  // modules whose pages draw it.
  const nix =
    spec === undefined ? [...new Set(paged.map((p) => p.module))].sort() : nixModulesOf(spec)
  if (nix.length > 0 && !nix.some((n) => ctx.modules.state(n) === 'on')) {
    return { kind: id, data: { tab }, off: true }
  }
  const load = thunk === undefined ? undefined : await thunk()
  if (paged.length === 0 && load !== undefined) return { kind: id, data: await load(tab, ctx) }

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
  return {
    kind: id,
    data: { ...mergeSlices([{ from: id, fields: rest }, ...slices]), tab },
    pages: slices.map((s) => s.from),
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

/**
 * A version or a pinned commit, and nothing else: anything a page reads lands
 * in a payload the browser holds.
 */
const PUBLIC_VAR = /^[A-Z][A-Z0-9_]*_(?:VERSION|REV)$/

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

/** A release feed by id: a module's own, then the services' table. Unknown is a page's mistake. */
function feedSource(id: string): ReleaseSource {
  const feed = curatedReleaseSource(id) ?? SERVICE_SOURCES[id]
  if (feed === undefined || feed === null) throw new Error(`no release feed ${id}`)
  return feed
}
