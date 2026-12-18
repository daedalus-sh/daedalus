import { controllerInput } from '../core/bridge'
import type { Ctx } from '../core/ctx'
import { EMPTY_GAP, type GapOptions, versionGap } from '../lib/dashboard/github'
import { curatedReleaseSource, type ReleaseSource } from '../lib/dashboard/image-repos'
import { imageFreshness, imageTag } from '../lib/dashboard/images'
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
export type ModulePayload = { kind: string; data: { tab: string }; off?: true }

/** One module, one tab, loaded with the capability set and nothing else. */
export async function loadModule(id: string, tab: string, ctx: Ctx): Promise<ModulePayload> {
  const pages = PAGE_DATA.get(pageKey(id, tab)) ?? []
  const thunk = LOADERS[pathOf(id)]
  if (pages.length === 0 && thunk === undefined) throw new Error(`no data module for ${id}`)
  const spec = moduleById(id)?.tabs.find((t) => t.id === tab)
  const nix = spec === undefined ? [] : nixModulesOf(spec)
  if (nix.length > 0 && !nix.some((n) => ctx.modules.state(n) === 'on')) {
    return { kind: id, data: { tab }, off: true }
  }
  const load = thunk === undefined ? undefined : await thunk()
  if (pages.length === 0 && load !== undefined) return { kind: id, data: await load(tab, ctx) }

  // Composed: what the category still feeds, then each page's slice.
  const { tab: _, ...rest } =
    load !== undefined && (load.covers?.(tab) ?? true) ? await load(tab, ctx) : { tab }
  const slices = await Promise.all(
    inTabOrder(pages, nix).map(async (p) => ({
      from: p.module,
      fields: await loadSlice(p.module, await p.load(), ctx),
    })),
  )
  return { kind: id, data: { ...mergeSlices([{ from: id, fields: rest }, ...slices]), tab } }
}

/**
 * One module's slice: its `load` over the module's declared calls and the
 * facts the server hands it. When the controller fills the slice's `input`
 * (core/bridge.ts), nothing is dialled: every call answers null and
 * `meta.owned` says so, for the data file to leave what the controller fills.
 */
export async function loadSlice(module: string, data: PageData, ctx: Ctx): Promise<object> {
  const owned = data.input !== undefined && controllerInput(data.input)
  const call: ModuleCall = owned
    ? async () => null
    : (name, inputs) => moduleCall(ctx, module, name, inputs)
  return data.load(call, pageMeta(ctx, owned))
}

/** `*_VERSION` alone: anything a page reads lands in a payload the browser holds. */
const VERSION_VAR = /^[A-Z][A-Z0-9_]*_VERSION$/

const SERVICE_SOURCES: Record<string, ReleaseSource> = releaseSources(serviceFeeds)

function pageMeta(ctx: Ctx, owned: boolean): PageMeta {
  return {
    owned,
    base: (app) => ctx.hosts.base(app),
    imageTag,
    freshness: imageFreshness,
    env: (name) => {
      if (!VERSION_VAR.test(name)) throw new Error(`a page reads only *_VERSION, not ${name}`)
      return ctx.env(name as ConfigName) || null
    },
    gap: async (source, version, opts) => {
      const feed = source.includes('/') ? { repo: source } : feedSource(source)
      const options: GapOptions = { ...feed.opts }
      if (opts?.tag !== undefined) options.tag = new RegExp(opts.tag)
      return versionGap(feed.repo, version, options)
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
