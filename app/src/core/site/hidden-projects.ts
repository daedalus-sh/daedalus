import type { Ctx } from '../ctx'
import { siteEdit } from './index'
import { moduleLists, readModulesFile } from './module-settings'

// The projects a coding-agent server keeps out of its list, switched from
// its page.
//
// site.json `modules.hiddenProjects.<id>` lists workspace roots; every other
// project stays shown (switched from its page, by the controller since 6.5.6:
// `t3code.set_t3_project_shown`). nix/platform/site.nix hands it to the stack as
// `fleet.site.hiddenProjects.<id>`. Where site.json is silent, the module's
// settings in modules.json hold the list (wave 6.5.5,
// core/site/module-settings.ts): an edit still goes to site.json, and one
// that ends where those settings are leaves it again. Like every site edit
// it goes to the draft and lands on the next Apply; what the server does
// with it is the stack's business (T3 Code's sync stops adding the project
// and removes it while it holds no thread).

/** The modules whose page has the switch. */
const MODULES = ['t3code'] as const

export type HidingModule = (typeof MODULES)[number]

export const isHidingModule = (id: string): id is HidingModule =>
  (MODULES as readonly string[]).includes(id)

/** An absolute path on one line: it reaches a shell script as one line of a list. */
export const ROOT = /^\/[^\n\r\0]{0,511}$/

/** The hidden roots as committed, and as the next Apply would write them. */
export async function hiddenProjects(
  ctx: Ctx,
  id: HidingModule,
): Promise<{ committed: string[]; desired: string[] }> {
  const [edit, file] = await Promise.all([siteEdit(ctx), readModulesFile()])
  const settings = moduleLists(file).hiddenProjects[id] ?? []
  return {
    committed: edit.committed?.modules.hiddenProjects[id] ?? settings,
    desired: edit.desired.modules.hiddenProjects[id] ?? settings,
  }
}
