import { controllerInput } from '../core/bridge'
import type { Ctx } from '../core/ctx'
import { EMPTY_GAP, type VersionGap, versionGap } from '../lib/dashboard/github'
import { curatedReleaseSource } from '../lib/dashboard/image-repos'
import { moduleCall } from '../lib/modules/call'
import { nixModulesOf } from '../lib/modules/manifest'
import { type ModuleCall, type PageData, pageKey, pagesByTab } from '../lib/modules/pages'
import { moduleById } from '../lib/modules/registry'
import type { ModuleLoader } from '../lib/modules/tabs'

// The server half of the module registry: one lazy import per module's
// `data/index.ts`, keyed by the directory the glob found it in.
//
// Lazy, because each module's data tree drags its whole upstream graph with
// it — every client it dials, every decoder it needs — and one request should
// load exactly one. Under `src/host/` because the thunks resolve to modules
// that need the machine; a client chunk must never hold this map.

const LOADERS = import.meta.glob<ModuleLoader>('../modules/*/data/index.ts', { import: 'load' })

// The tabs a module page feeds from its module's declared calls
// (lib/modules/pages.ts): found by file name, so the engine names no module,
// and loaded alone, so a tab here never loads its category's data tree.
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
  const page = PAGE_DATA.get(pageKey(id, tab))
  const thunk = LOADERS[pathOf(id)]
  if (page === undefined && thunk === undefined) throw new Error(`no data module for ${id}`)
  const spec = moduleById(id)?.tabs.find((t) => t.id === tab)
  const nix = spec === undefined ? [] : nixModulesOf(spec)
  if (nix.length > 0 && !nix.some((n) => ctx.modules.state(n) === 'on')) {
    return { kind: id, data: { tab }, off: true }
  }
  if (page !== undefined) {
    return { kind: id, data: await loadPage(page.module, await page.load(), ctx, tab) }
  }
  if (thunk === undefined) throw new Error(`no data module for ${id}`)
  const load = await thunk()
  return { kind: id, data: await load(tab, ctx) }
}

/**
 * A module page's data: its `load` over the module's declared calls, and the
 * release gap of the `version` it answers, read from the module's release
 * feed as every loader before the move did. When the controller fills the
 * page's input (`input`, core/bridge.ts), nothing is dialled: every call
 * answers null and the gap is empty, for the controller to fill both.
 */
export async function loadPage(module: string, data: PageData, ctx: Ctx, tab: string) {
  const owned = data.input !== undefined && controllerInput(data.input)
  const call: ModuleCall = owned
    ? async () => null
    : (name, inputs) => moduleCall(ctx, module, name, inputs)
  const fields: Record<string, unknown> = { ...(await data.load(call)) }
  if ('version' in fields) {
    const version = typeof fields.version === 'string' ? fields.version : null
    fields.gap = owned ? EMPTY_GAP : await releaseGap(module, version)
  }
  return { ...fields, tab }
}

/** The gap between `version` and the module's release feed, or none when it has no feed. */
async function releaseGap(module: string, version: string | null): Promise<VersionGap> {
  const source = curatedReleaseSource(module)
  if (source === null) return { ...EMPTY_GAP, installed: version }
  return versionGap(source.repo, version, source.opts)
}
