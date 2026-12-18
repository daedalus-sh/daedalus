import type { WebOverride } from '../../lib/module-switch'
import type { SiteDocument } from './file'
import { moduleLists } from './module-settings'

// The module keys in force, once the controller writes them (wave 6.5.5,
// `modulesWriter = "core"`). site.json no longer holds them: a module's
// switch, its label, roster and hidden list are in modules.json, and an
// app's reach in network.json. What a draft says is compared with what is in
// force, as the build reads it — the document where it holds a key, the
// files where it is silent — so a draft that still holds the keys a
// migrating Apply moved, with the values it moved, is no change. The
// controller compares the same way (controller-core render/preview.rs
// `KeysIn::Files`).

type Obj = Record<string, unknown>
const isObj = (v: unknown): v is Obj => typeof v === 'object' && v !== null && !Array.isArray(v)

/** The moved files, parsed: `modules.json` and the committed `network.json`. */
export type MovedFiles = { modules: unknown; network: unknown }

/**
 * What the moved files hold for one hostname: its label in modules.json
 * (`modules.<name>.settings.label`), its reach in network.json
 * (`overrides.http.<name>.reach`, `public` or `home`), each null where the
 * file says nothing.
 */
export function movedWeb(modules: unknown, network: unknown, name: string): WebOverride {
  const entry = isObj(modules) && isObj(modules.modules) ? modules.modules[name] : undefined
  const settings = isObj(entry) && isObj(entry.settings) ? entry.settings : {}
  const overrides = isObj(network) && isObj(network.overrides) ? network.overrides : {}
  const row = isObj(overrides.http) ? overrides.http[name] : undefined
  const reach = isObj(row) ? row.reach : undefined
  return {
    label: typeof settings.label === 'string' ? settings.label : null,
    public: reach === 'public' ? true : reach === 'home' ? false : null,
  }
}

/** The moved files while the controller writes the module keys; null while site.json holds them. */
export async function movedFiles(): Promise<MovedFiles | null> {
  const { moduleKeysInSite } = await import('../../host/contract/domains/apply')
  if (await moduleKeysInSite()) return null
  const { readModulesFile } = await import('./module-settings')
  const { readCommittedNetwork } = await import('./network-edit')
  const network = await readCommittedNetwork()
  let parsed: unknown = null
  if (network.kind === 'read') {
    try {
      parsed = JSON.parse(network.text)
    } catch {
      parsed = null
    }
  }
  return { modules: await readModulesFile(), network: parsed }
}

/**
 * `doc` with the module keys the files hold laid under it, where it is
 * silent. A web entry the document holds is whole: its nulls are the
 * operator's "back to the host's word", so nothing is filled into it.
 */
export function withKeysInForce(doc: SiteDocument, files: MovedFiles): SiteDocument {
  const enabled: Record<string, boolean> = {}
  const web: Record<string, WebOverride> = {}
  const all = isObj(files.modules) && isObj(files.modules.modules) ? files.modules.modules : {}
  for (const [id, entry] of Object.entries(all)) {
    if (isObj(entry) && typeof entry.enabled === 'boolean') enabled[id] = entry.enabled
  }
  const overrides =
    isObj(files.network) && isObj(files.network.overrides) ? files.network.overrides : {}
  const http = isObj(overrides.http) ? overrides.http : {}
  for (const name of new Set([...Object.keys(all), ...Object.keys(http)])) {
    const w = movedWeb(files.modules, files.network, name)
    if (w.label !== null || w.public !== null) web[name] = w
  }
  const lists = moduleLists(files.modules)
  const m = doc.modules
  return {
    ...doc,
    modules: {
      enabled: { ...enabled, ...m.enabled },
      web: { ...web, ...m.web },
      players: { ...lists.players, ...m.players },
      hiddenProjects: { ...lists.hiddenProjects, ...m.hiddenProjects },
    },
  }
}
