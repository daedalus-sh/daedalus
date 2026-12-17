import { readFile } from 'node:fs/promises'
import { join } from 'node:path'
import { env } from '../../host/env'
import { arrayOf, bool, decode, obj, optional, str } from '../../lib/contract/decode'
import type { RosterPlayer } from '../../lib/module-switch'

// The rosters and hidden lists a module's settings hold in modules.json.
//
// Since Daedalus 1.0 wave 6.5.5 a game server's roster and a coding-agent
// server's hidden projects are module settings: `modules.<id>.settings.players`
// and `.hiddenProjects` (spec 1), read by nix for any module that declares no
// option of that name (nix/platform/lib/modules-lib.nix). site.json's
// `modules.players.<id>` / `.hiddenProjects.<id>`, while it names one, still
// wins (nix/platform/site.nix): the pages write there until the writer moves.
// So what is in force for an id is site.json's list when it names the id, and
// these settings when it is silent.
//
// Read as the controller reads them (controller-core render/preview.rs
// `in_force`): a file that is absent or unreadable is no settings, and an id
// whose value does not decode is skipped.

export type ModuleLists = {
  players: Record<string, RosterPlayer[]>
  hiddenProjects: Record<string, string[]>
}

const roster = arrayOf(obj({ name: str, uuid: str, op: optional(bool, false) }))
const roots = arrayOf(str)

/** `modules.json` as committed, parsed; null when absent or not JSON. */
export async function readModulesFile(): Promise<unknown> {
  try {
    return JSON.parse(await readFile(join(env.get('SITE_PATH'), 'modules.json'), 'utf8'))
  } catch {
    return null
  }
}

/** The lists the module settings in `file` (as `readModulesFile` returns it) hold. */
export function moduleLists(file: unknown): ModuleLists {
  const out: ModuleLists = { players: {}, hiddenProjects: {} }
  const all = isObject(file) ? file.modules : undefined
  if (!isObject(all)) return out
  for (const [id, entry] of Object.entries(all)) {
    const settings = isObject(entry) ? entry.settings : undefined
    if (!isObject(settings)) continue
    if ('players' in settings) {
      try {
        out.players[id] = decode(roster, settings.players)
      } catch {
        // Not a roster: skipped, as the controller skips it.
      }
    }
    if ('hiddenProjects' in settings) {
      try {
        out.hiddenProjects[id] = decode(roots, settings.hiddenProjects)
      } catch {
        // Not a list of roots: skipped.
      }
    }
  }
  return out
}

/** Each id's list as site.json says it, or the module settings' where site.json is silent. */
export function inForce<T>(
  site: Record<string, T[]>,
  settings: Record<string, T[]>,
): Record<string, T[]> {
  return { ...settings, ...site }
}

function isObject(v: unknown): v is Record<string, unknown> {
  return v !== null && typeof v === 'object' && !Array.isArray(v)
}
