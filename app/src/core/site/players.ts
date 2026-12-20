import { getJsonResult } from '../../lib/http'
import type { RosterPlayer } from '../../lib/module-switch'
import type { Ctx } from '../ctx'
import { saveSiteEdit, siteEdit } from './index'
import { moduleLists, readModulesFile } from './module-settings'

// A game server's roster, edited from its page.
//
// site.json `modules.players.<id>` is the whole list — who may join and who
// may run commands — and nix/platform/site.nix hands it to the stack as
// `fleet.site.players.<id>`. Where site.json is silent, the module's settings
// in modules.json hold it (wave 6.5.5, core/site/module-settings.ts): an edit
// still goes to site.json, and one that ends where those settings are leaves
// it again, the way a switch put back to the host's word does. Like every site edit it goes to the draft and
// lands on the next Apply; how the running server takes it is the stack's
// business (the Minecraft stack reloads its whitelist in place, so an Apply
// kicks nobody who stays on the list).
//
// What this file adds is the vendor: a name is never written until the
// vendor has said which account it is, and the entry carries the vendor's
// id for it. So a typo is refused here with a sentence, rather than reaching
// a server that looks it up at start and dies of it — the way this box's
// Minecraft server once spent an hour green and dead.

/** The modules with a roster, and the vendor each resolves names against. */
const VENDORS = {
  minecraft: { lookup: lookupMojang, label: 'Java account' },
} as const

export type RosterModule = keyof typeof VENDORS

export const isRosterModule = (id: string): id is RosterModule => id in VENDORS

/** Mojang's own rule for a Java name, and fleet.site.players' check on it. */
const NAME = /^[A-Za-z0-9_]{1,16}$/

/** 32 hex digits → the dashed, lower-case form the document and servers use. */
function dashed(id: string): string {
  const h = id.toLowerCase()
  return `${h.slice(0, 8)}-${h.slice(8, 12)}-${h.slice(12, 16)}-${h.slice(16, 20)}-${h.slice(20)}`
}

type Lookup = { ok: true; player: { name: string; uuid: string } } | { ok: false; reason: string }

/**
 * A name → the account Mojang says it is, with the spelling Mojang keeps.
 * A 404 is an answer ("no such account"); anything else unanswered is
 * "could not ask", and never read as either.
 */
async function lookupMojang(name: string): Promise<Lookup> {
  const r = await getJsonResult<{ id?: string; name?: string }>(
    `https://api.mojang.com/users/profiles/minecraft/${encodeURIComponent(name)}`,
  )
  if (!r.ok) {
    return r.reason.status === 404 || r.reason.status === 204
      ? { ok: false, reason: `no Java account is called ${name}` }
      : { ok: false, reason: 'Mojang did not answer — try again in a moment' }
  }
  const { id, name: canonical } = r.value
  if (typeof id !== 'string' || !/^[0-9a-f]{32}$/i.test(id) || typeof canonical !== 'string') {
    return { ok: false, reason: 'Mojang answered with something that is not an account' }
  }
  return { ok: true, player: { name: canonical, uuid: dashed(id) } }
}

async function lookupPlayer(id: RosterModule, raw: string): Promise<Lookup> {
  const name = raw.trim()
  if (!NAME.test(name)) {
    return { ok: false, reason: 'a Java name is 1–16 letters, digits or underscores' }
  }
  return VENDORS[id].lookup(name)
}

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

/** The same accounts, each with the same name and op, in any order. */
function sameRoster(a: RosterPlayer[], b: RosterPlayer[]): boolean {
  const key = (ps: RosterPlayer[]) =>
    JSON.stringify(
      ps
        .map((p) => [p.uuid, p.name, p.op] as const)
        .sort(([x], [y]) => (x < y ? -1 : x > y ? 1 : 0)),
    )
  return key(a) === key(b)
}

type Outcome = { ok: true; player?: RosterPlayer } | { ok: false; reason: string }

async function writeRoster(ctx: Ctx, id: RosterModule, next: RosterPlayer[]): Promise<void> {
  const [edit, file] = await Promise.all([siteEdit(ctx), readModulesFile()])
  const players = { ...edit.desired.modules.players }
  // site.json silent and the list what the module settings already hold: it
  // leaves the document. Otherwise it is written, an empty one too, which
  // says "nobody" over those settings.
  const silent = edit.committed?.modules.players[id] === undefined
  if (silent && sameRoster(next, moduleLists(file).players[id] ?? [])) delete players[id]
  else players[id] = next
  await saveSiteEdit(ctx, { 'modules.players': players })
}

/** Resolve a name and put the account on the draft roster. */
export async function addPlayer(
  ctx: Ctx,
  id: RosterModule,
  name: string,
  op: boolean,
): Promise<Outcome> {
  const found = await lookupPlayer(id, name)
  if (!found.ok) return found
  const { desired } = await roster(ctx, id)
  if (desired.some((p) => p.uuid === found.player.uuid)) {
    return { ok: false, reason: `${found.player.name} is already on the list` }
  }
  const player = { ...found.player, op }
  await writeRoster(ctx, id, [...desired, player])
  return { ok: true, player }
}

export async function removePlayer(ctx: Ctx, id: RosterModule, uuid: string): Promise<Outcome> {
  const { desired } = await roster(ctx, id)
  if (!desired.some((p) => p.uuid === uuid)) return { ok: false, reason: 'not on the list' }
  await writeRoster(
    ctx,
    id,
    desired.filter((p) => p.uuid !== uuid),
  )
  return { ok: true }
}

export async function setPlayerOp(
  ctx: Ctx,
  id: RosterModule,
  uuid: string,
  op: boolean,
): Promise<Outcome> {
  const { desired } = await roster(ctx, id)
  if (!desired.some((p) => p.uuid === uuid)) return { ok: false, reason: 'not on the list' }
  await writeRoster(
    ctx,
    id,
    desired.map((p) => (p.uuid === uuid ? { ...p, op } : p)),
  )
  return { ok: true }
}
