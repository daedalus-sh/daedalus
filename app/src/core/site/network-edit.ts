import { readFile } from 'node:fs/promises'
import { join } from 'node:path'
import { env } from '../../host/env'
import type { Ctx } from '../ctx'
import {
  body,
  type Committed,
  decodeEditable,
  editableOf,
  type JsonObj,
  MEMBER,
  type NetworkEditable,
  plan,
  same,
} from './network-file'

// The Network screen's writer (wave 6.6.5): an edit to site/network.json goes
// into the site draft (./draft-store.ts) beside the site document's fields,
// and reaches the file with the next Apply, through the same preview, commit
// and rebuild as every other site edit (host/apply-flow.ts). Nothing here
// writes the file.
//
// An edit is checked against what the box was built with, the `connectivity`
// export (nix/stacks/daedalus/network-view.nix): a run moves only to an exit
// its module declares it eligible for, a forward proxy is chosen only for a
// direct client and only among the peers it is allowed, and an exit is
// removed only when nothing runs through it. The build checks the rest
// (allocations.nix, exit-placement.nix) and refuses the switch, not the box.

export type NetworkEdit =
  | { kind: 'run'; id: string; exit: string | null }
  | { kind: 'app'; id: string; exit: string | null }
  | { kind: 'proxy'; id: string; peer: string | null }
  | {
      kind: 'addExit'
      name: string
      vault: string
      keyExpiry: string
      reminderDates: readonly string[]
    }
  | { kind: 'removeExit'; name: string }

/** What the screen shows of the draft. */
export type NetworkDraft = {
  /** The parts as committed; null when the file cannot be read or decoded. */
  committed: NetworkEditable | null
  /** What an Apply would write now. */
  desired: NetworkEditable
  /** The bar's words for the difference. */
  changes: string[]
  /** Why an Apply carrying it would be refused, or null. */
  blocked: string | null
}

/** The facts an edit is checked against: the built system's. */
export type Facts = {
  exits: Record<string, { tenants: string[] }>
  runs: Record<string, { app: string | null; exit: string; eligible: string[] }>
  proxies: Record<string, { allowed: string[] }>
}

type Obj = Record<string, unknown>
const isObj = (v: unknown): v is Obj => typeof v === 'object' && v !== null && !Array.isArray(v)

/** The committed file, as the Apply sees it. */
export async function readCommittedNetwork(): Promise<Committed> {
  try {
    return {
      kind: 'read',
      text: await readFile(join(env.get('SITE_PATH'), 'network.json'), 'utf8'),
    }
  } catch (error) {
    if (error instanceof Error && 'code' in error && error.code === 'ENOENT') {
      return { kind: 'missing' }
    }
    return { kind: 'unreadable' }
  }
}

/** The member of a stored draft value, undecoded; undefined when there is none. */
export function memberOf(value: unknown): unknown {
  return isObj(value) ? value[MEMBER] : undefined
}

function committedEditable(c: Committed): NetworkEditable | null {
  if (c.kind === 'missing') return { exits: {}, overrides: {} }
  if (c.kind === 'unreadable') return null
  const b = body(c.text)
  return b === null ? null : editableOf(b)
}

/** The draft's network edit against the committed file. */
export async function networkDraft(ctx: Pick<Ctx, 'controller' | 'store'>): Promise<NetworkDraft> {
  const { draftStore } = await import('./draft-store')
  const [{ value }, committed] = await Promise.all([
    (await draftStore(ctx)).read(),
    readCommittedNetwork(),
  ])
  return view(committed, memberOf(value))
}

export function view(committed: Committed, member: unknown): NetworkDraft {
  const base = committedEditable(committed)
  const p = plan(committed, member)
  const desired = decodeEditable(member) ?? base ?? { exits: {}, overrides: {} }
  return {
    committed: base,
    desired,
    changes: p === null || typeof p === 'string' ? [] : p.fields,
    blocked: typeof p === 'string' ? p : null,
  }
}

const SLUG = /^[a-z][a-z0-9-]{0,52}$/
const DATE = /^([1-9][0-9]{3})-(0[1-9]|1[0-2])-(0[1-9]|[12][0-9]|3[01])$/

/** A calendar date, as allocations.nix reads one. */
function isDate(s: unknown): s is string {
  if (typeof s !== 'string') return false
  const m = DATE.exec(s)
  if (m === null) return false
  const [y, mo, d] = [Number(m[1]), Number(m[2]), Number(m[3])]
  return new Date(Date.UTC(y, mo - 1, d)).getUTCDate() === d
}

const sectionOf = (o: Obj, key: string): Obj => {
  const s = o[key]
  return isObj(s) ? { ...s } : {}
}

/** The exits an override names, by section. */
function named(overrides: Obj): string[] {
  const out: string[] = []
  for (const key of ['runs', 'apps']) {
    for (const row of Object.values(sectionOf(overrides, key))) {
      if (isObj(row) && typeof row.exit === 'string') out.push(row.exit)
    }
  }
  return out
}

/**
 * One edit laid over the current desired parts. Throws, with the sentence the
 * screen shows, when the built system or the file's own rules refuse it.
 */
export function applyEdit(
  current: NetworkEditable,
  edit: NetworkEdit,
  facts: Facts,
): NetworkEditable {
  const exits = { ...current.exits }
  const overrides = { ...current.overrides }
  const put = (key: string, id: string, value: JsonObj | string | null) => {
    const s = sectionOf(overrides, key)
    if (value === null) delete s[id]
    else s[id] = value
    if (Object.keys(s).length === 0) delete overrides[key]
    else overrides[key] = s as JsonObj
  }
  switch (edit.kind) {
    case 'run': {
      const run = facts.runs[edit.id]
      if (run === undefined) throw new Error(`${edit.id} goes out through no VPN exit`)
      if (edit.exit !== null && !run.eligible.includes(edit.exit)) {
        throw new Error(
          `${edit.id} cannot go out through ${edit.exit}: its module allows ${run.eligible.join(', ')}`,
        )
      }
      put('runs', edit.id, edit.exit === null ? null : { exit: edit.exit })
      break
    }
    case 'app': {
      const runs = Object.entries(facts.runs).filter(([, r]) => r.app === edit.id)
      if (runs.length === 0) throw new Error(`${edit.id} has no container behind a VPN exit`)
      if (edit.exit !== null) {
        const exit = edit.exit
        const refused = runs.filter(([, r]) => !r.eligible.includes(exit)).map(([id]) => id)
        if (refused.length > 0) {
          throw new Error(`${refused.join(', ')} cannot go out through ${exit}`)
        }
      }
      put('apps', edit.id, edit.exit === null ? null : { exit: edit.exit })
      break
    }
    case 'proxy': {
      if (facts.runs[edit.id] !== undefined) {
        throw new Error(`${edit.id} goes out through a VPN exit; it takes no forward proxy`)
      }
      const client = facts.proxies[edit.id]
      if (client === undefined)
        throw new Error(`${edit.id} is not a direct client with forward proxies`)
      if (edit.peer !== null && !client.allowed.includes(edit.peer)) {
        throw new Error(`${edit.peer} is not a forward proxy ${edit.id} is allowed`)
      }
      put('proxies', edit.id, edit.peer)
      break
    }
    case 'addExit': {
      const { name, vault, keyExpiry, reminderDates } = edit
      if (!SLUG.test(name) || name.endsWith('-exporter')) {
        throw new Error(
          'An exit is named by its owner container: lowercase letters, digits and dashes',
        )
      }
      if (name in exits) throw new Error(`exit ${name} exists`)
      if (!SLUG.test(vault))
        throw new Error('The vault is a module ID: lowercase letters, digits and dashes')
      const taken = Object.entries(exits).find(([, row]) => isObj(row) && row.vault === vault)
      if (taken !== undefined) throw new Error(`exit ${taken[0]} already uses the vault ${vault}`)
      if (!isDate(keyExpiry)) throw new Error('The key expiry is a date, YYYY-MM-DD')
      if (reminderDates.length === 0 || !reminderDates.every((d) => isDate(d) && d < keyExpiry)) {
        throw new Error('At least one reminder date, each before the key expiry')
      }
      exits[name] = { keyExpiry, reminderDates: [...reminderDates], vault }
      break
    }
    case 'removeExit': {
      if (!(edit.name in exits)) throw new Error(`exit ${edit.name} does not exist`)
      const tenants = facts.exits[edit.name]?.tenants ?? []
      if (tenants.length > 0) {
        throw new Error(`exit ${edit.name} still carries ${tenants.join(', ')}: move them first`)
      }
      if (named(overrides).includes(edit.name)) {
        throw new Error(`a move in the draft names exit ${edit.name}: undo it first`)
      }
      delete exits[edit.name]
      break
    }
  }
  return { exits, overrides }
}

/** The built facts, from the `connectivity` export; null when it cannot be read. */
export async function readFacts(): Promise<Facts | null> {
  try {
    const raw: unknown = JSON.parse(
      await readFile(join(env.get('EXPORT_DIR'), 'connectivity.json'), 'utf8'),
    )
    if (!isObj(raw) || raw.domain !== 'connectivity' || raw.schemaVersion !== 1) return null
    const data = raw.data
    if (!isObj(data) || !isObj(data.exits) || !isObj(data.runs) || !isObj(data.proxies)) return null
    return data as unknown as Facts
  } catch {
    return null
  }
}

/** A save applies its edit again to a draft another edit moved, this many times. */
const SAVE_ATTEMPTS = 3

/**
 * Record one network edit in the site draft. The member is dropped when the
 * parts equal the committed ones, and the whole draft when nothing else is in
 * it either, as a site edit undone is.
 */
export async function saveNetworkEdit(ctx: Ctx, edit: NetworkEdit): Promise<NetworkDraft> {
  const facts = await readFacts()
  if (facts === null)
    throw new Error(
      'The network the box was built with cannot be read; try again after the next rebuild',
    )
  const { draftStore } = await import('./draft-store')
  const { siteEdit, changesBetween } = await import('./index')
  for (let attempt = 0; attempt < SAVE_ATTEMPTS; attempt++) {
    const store = await draftStore(ctx)
    // The revision first, as saveSiteEdit does: an edit that lands in between
    // makes this write a conflict, and the edit is laid over the newer draft.
    const { revision, value } = await store.read()
    const committed = await readCommittedNetwork()
    const base = committedEditable(committed)
    if (base === null)
      throw new Error('network.json cannot be read or does not decode; nothing was changed')
    const member = memberOf(value)
    const current = member === undefined ? base : decodeEditable(member)
    if (current === null)
      throw new Error("The draft's network edit does not decode; discard the draft")
    const next = applyEdit(current, edit, facts)
    const site = await siteEdit(ctx)
    const doc: Obj = isObj(value) ? { ...value } : { ...site.desired }
    const unchanged = same(next, base)
    if (unchanged) delete doc[MEMBER]
    else doc[MEMBER] = next
    const siteUnchanged =
      site.committed !== null && changesBetween(site.committed, site.desired).length === 0
    const stored = unchanged && siteUnchanged ? null : doc
    if (await store.write(revision, stored, 'app')) {
      return view(committed, stored === null ? undefined : memberOf(stored))
    }
  }
  throw new Error('the site draft kept changing while this edit was saved; try again')
}

/** What the Apply reads of the network: the file, the draft's member and the plan. */
export async function networkApply(ctx: Pick<Ctx, 'controller' | 'store'>): Promise<{
  file: Committed
  member: unknown
  planned: ReturnType<typeof plan>
}> {
  const { draftStore } = await import('./draft-store')
  const [{ value }, file] = await Promise.all([
    (await draftStore(ctx)).read(),
    readCommittedNetwork(),
  ])
  const member = memberOf(value)
  return { file, member, planned: plan(file, member) }
}
