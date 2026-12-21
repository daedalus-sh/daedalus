// site/network.json in the site draft (wave 6.6.5, on the 6.5 path). Pure.
//
// The draft is the site draft: beside the site document's fields it may hold
// one member, `networkFile`, with the two parts of network.json the Network
// screen edits, whole: `exits` and `overrides` (each run's or app's exit,
// each direct client's forward proxy, each web app's reach). Everything else
// in the file (`allocations`) comes from the committed one, so an old draft
// never pins an allocation the configuration moved. No member is no edit:
// the file is neither read for the Apply nor written.
//
// Mirrors agent/controller-core/src/apply/network.rs: the same desired body,
// the same words on the bar, the same bytes (the managed form: the header
// line, then `jq -S` of the body). Since 6.5.6 the controller alone renders
// it for an Apply; this copy reads the draft for the Network screen.

export const MEMBER = 'networkFile'
export const NAME = 'network'

export const UNREADABLE = 'Cannot read network.json. Check file access before applying.'
export const INVALID =
  'Invalid network.json, or a network edit that does not decode. Check the file, or discard the draft, before applying.'

type Obj = Record<string, unknown>

// JSON all the way down, so the screen can be handed it as it is.
type Json = string | number | boolean | null | Json[] | { [k: string]: Json }
export type JsonObj = { [k: string]: Json }
/** The draft's member: the two edited parts of the file, whole. */
export type NetworkEditable = { exits: JsonObj; overrides: JsonObj }

/** The committed file as the Apply sees it. */
export type Committed =
  | { kind: 'missing' }
  | { kind: 'read'; text: string }
  | { kind: 'unreadable' }

export type Planned = { render: string; fields: string[] }

const isObj = (v: unknown): v is Obj => typeof v === 'object' && v !== null && !Array.isArray(v)

const HEADER = '{"managedBy":"daedalus","version":1,'

/** A managed file's body: the header line checked, its two fields removed. Null: not one. */
export function body(text: string): Obj | null {
  if (!text.startsWith(HEADER)) return null
  let parsed: unknown
  try {
    parsed = JSON.parse(text)
  } catch {
    return null
  }
  if (!isObj(parsed)) return null
  const { managedBy: _m, version: _v, ...rest } = parsed
  for (const part of ['exits', 'overrides']) {
    if (part in rest && !isObj(rest[part])) return null
  }
  return rest
}

/** The member, exactly: `exits` and `overrides`, both objects. */
export function decodeEditable(v: unknown): NetworkEditable | null {
  if (!isObj(v) || Object.keys(v).length !== 2) return null
  const { exits, overrides } = v
  return isObj(exits) && isObj(overrides)
    ? { exits: exits as JsonObj, overrides: overrides as JsonObj }
    : null
}

/** The editable parts of a body, absent ones empty. */
export function editableOf(b: Obj): NetworkEditable {
  return {
    exits: (isObj(b.exits) ? b.exits : {}) as JsonObj,
    overrides: (isObj(b.overrides) ? b.overrides : {}) as JsonObj,
  }
}

/** Byte order, as Rust's BTreeMap sorts: the ids here are ASCII. */
const sorted = (keys: Iterable<string>): string[] =>
  [...new Set(keys)].sort((a, b) => (a < b ? -1 : a > b ? 1 : 0))

/** `jq -S .`: two-space indent, keys sorted at every level, `[]`/`{}` empty. */
function jq(v: unknown, indent: number): string {
  const pad = (n: number) => ' '.repeat(n)
  if (Array.isArray(v)) {
    if (v.length === 0) return '[]'
    return `[\n${v.map((x) => pad(indent + 2) + jq(x, indent + 2)).join(',\n')}\n${pad(indent)}]`
  }
  if (isObj(v)) {
    const keys = sorted(Object.keys(v))
    if (keys.length === 0) return '{}'
    return `{\n${keys
      .map((k) => `${pad(indent + 2)}${JSON.stringify(k)}: ${jq(v[k], indent + 2)}`)
      .join(',\n')}\n${pad(indent)}}`
  }
  return JSON.stringify(v)
}

/** The managed form of a body. */
export function render(b: Obj): string {
  const pretty = jq(b, 0)
  const nl = pretty.indexOf('\n')
  return `${HEADER}\n${nl === -1 ? '' : pretty.slice(nl + 1)}\n`
}

/** Deep equality as JSON values (key order ignored). */
export function same(a: unknown, b: unknown): boolean {
  return jq(a, 0) === jq(b, 0)
}

const section = (b: Obj, key: string): Obj => (isObj(b[key]) ? b[key] : {})

/** The bar's words, in one order: exits, then each override section by name, each by id. */
export function words(before: Obj, after: Obj): string[] {
  const out: string[] = []
  const [ea, eb] = [section(before, 'exits'), section(after, 'exits')]
  for (const k of sorted([...Object.keys(ea), ...Object.keys(eb)])) {
    const [x, y] = [ea[k], eb[k]]
    if (x === undefined && y !== undefined) out.push(`exit ${k} added`)
    else if (x !== undefined && y === undefined) out.push(`exit ${k} removed`)
    else if (!same(x, y)) out.push(`exit ${k} changed`)
  }
  const [oa, ob] = [section(before, 'overrides'), section(after, 'overrides')]
  for (const s of sorted([...Object.keys(oa), ...Object.keys(ob)])) {
    const [sa, sb] = [oa[s], ob[s]]
    if (same(sa, sb)) continue
    const ma = sa === undefined ? {} : isObj(sa) ? sa : null
    const mb = sb === undefined ? {} : isObj(sb) ? sb : null
    if (ma === null || mb === null) {
      out.push(`overrides.${s} changed`)
      continue
    }
    for (const id of sorted([...Object.keys(ma), ...Object.keys(mb)])) {
      const [x, y] = [ma[id], mb[id]]
      if (same(x, y)) continue
      const exit = isObj(y) && typeof y.exit === 'string' ? y.exit : null
      if (s === 'runs') {
        out.push(
          y === undefined
            ? `${id} on its default exit`
            : exit !== null
              ? `${id} through ${exit}`
              : `${id} changed`,
        )
      } else if (s === 'apps') {
        out.push(
          y === undefined
            ? `${id} (all its containers) on their default exit`
            : exit !== null
              ? `${id} (all its containers) through ${exit}`
              : `${id} changed`,
        )
      } else if (s === 'proxies') {
        out.push(
          y === undefined
            ? `${id} without a forward proxy`
            : typeof y === 'string'
              ? `${id} through ${y}`
              : `${id} changed`,
        )
      } else {
        out.push(`${id} changed`)
      }
    }
  }
  return out
}

/**
 * The file an Apply writes for this draft. Null: the draft holds no network
 * edit, or one that changes nothing. A string: why it cannot be planned
 * (UNREADABLE, INVALID).
 */
export function plan(committed: Committed, member: unknown): Planned | null | string {
  if (member === undefined || member === null) return null
  const edit = decodeEditable(member)
  if (edit === null) return INVALID
  let before: Obj
  if (committed.kind === 'missing') before = {}
  else if (committed.kind === 'unreadable') return UNREADABLE
  else {
    const b = body(committed.text)
    if (b === null) return INVALID
    before = b
  }
  const after = { ...before, exits: edit.exits, overrides: edit.overrides }
  const fields = words(before, after)
  return fields.length === 0 ? null : { render: render(after), fields }
}
