import type { RosterPlayer } from '../../lib/module-switch'
import type { Ctx } from '../ctx'
import { siteEdit } from './index'
import { moduleLists, readModulesFile } from './module-settings'

// A game server's roster, as its page reads it.
//
// site.json `modules.players.<id>` is the whole list — who may join and who
// may run commands — and nix/platform/site.nix hands it to the stack as
// `fleet.site.players.<id>`. Where site.json is silent, the module's settings
// in modules.json hold it (wave 6.5.5, core/site/module-settings.ts).
//
// Editing it is the controller's since 6.5.6 (`players.*`, agent
// service/web/site.rs): the vendor lookup that refuses a name until
// the vendor has said which account it is happens there, through the edge
// reader's fenced Mojang verb.

/** The modules with a roster. */
const ROSTERS = { minecraft: true } as const

export type RosterModule = keyof typeof ROSTERS

export const isRosterModule = (id: string): id is RosterModule => id in ROSTERS

/** The roster as committed, and as the next Apply would write it. */
export async function roster(
  ctx: Ctx,
  id: RosterModule,
): Promise<{ committed: RosterPlayer[]; desired: RosterPlayer[] }> {
  const [edit, file] = await Promise.all([siteEdit(ctx), readModulesFile()])
  const settings = moduleLists(file).players[id] ?? []
  return {
    committed: edit.committed?.modules.players[id] ?? settings,
    desired: edit.desired.modules.players[id] ?? settings,
  }
}
