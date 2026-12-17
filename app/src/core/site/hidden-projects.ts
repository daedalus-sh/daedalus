import type { Ctx } from '../ctx'
import { saveSiteEdit, siteEdit } from './index'
import { moduleLists, readModulesFile } from './module-settings'

// The projects a coding-agent server keeps out of its list, switched from
// its page.
//
// site.json `modules.hiddenProjects.<id>` lists workspace roots; every other
// project stays shown. nix/platform/site.nix hands it to the stack as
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

/** Show or hide one project on the draft. Idempotent: the same switch twice is one edit. */
export async function setProjectShown(
  ctx: Ctx,
  id: HidingModule,
  root: string,
  shown: boolean,
): Promise<{ ok: true } | { ok: false; reason: string }> {
  if (!ROOT.test(root)) return { ok: false, reason: 'a project is named by its absolute path' }
  const [edit, file] = await Promise.all([siteEdit(ctx), readModulesFile()])
  const settings = moduleLists(file).hiddenProjects[id] ?? []
  const all = { ...edit.desired.modules.hiddenProjects }
  const rest = (all[id] ?? settings).filter((r) => r !== root)
  const next = shown ? rest : [...rest, root].sort()
  // site.json silent and the list what the settings hold: it leaves the
  // document. Otherwise it is written, an empty one too.
  const same = (a: string[], b: string[]) =>
    JSON.stringify([...new Set(a)].sort()) === JSON.stringify([...new Set(b)].sort())
  if (edit.committed?.modules.hiddenProjects[id] === undefined && same(next, settings))
    delete all[id]
  else all[id] = next
  await saveSiteEdit(ctx, { 'modules.hiddenProjects': all })
  return { ok: true }
}
