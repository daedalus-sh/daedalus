// A structural diff of two JSON values and its inverse, for league_frames
// (host/schema.ts): a live game's body moves by a few numbers a second, so a
// frame stores what changed against the frame before it, not the 40 kB.
//
// Objects and same-length arrays are walked key by key; anything else that
// differs is replaced whole. `set` holds [path, value] pairs, `del` the
// paths of object keys that went. apply(a, diff(a, b)) deep-equals b.

export type Path = (string | number)[]
export type Diff = { set: [Path, unknown][]; del: Path[] }

const isObject = (v: unknown): v is Record<string, unknown> =>
  typeof v === 'object' && v !== null && !Array.isArray(v)

function same(a: unknown, b: unknown): boolean {
  if (a === b) return true
  if (typeof a !== typeof b || a === null || b === null || typeof a !== 'object') return false
  return JSON.stringify(a) === JSON.stringify(b)
}

export function diff(a: unknown, b: unknown): Diff {
  const out: Diff = { set: [], del: [] }
  walk(a, b, [], out)
  return out
}

function walk(a: unknown, b: unknown, path: Path, out: Diff): void {
  if (Array.isArray(a) && Array.isArray(b) && a.length === b.length) {
    for (let i = 0; i < a.length; i++) walk(a[i], b[i], [...path, i], out)
    return
  }
  if (isObject(a) && isObject(b)) {
    for (const k of Object.keys(a)) {
      if (!Object.hasOwn(b, k)) out.del.push([...path, k])
    }
    for (const k of Object.keys(b)) {
      if (!Object.hasOwn(a, k)) out.set.push([[...path, k], b[k]])
      else walk(a[k], b[k], [...path, k], out)
    }
    return
  }
  if (!same(a, b)) out.set.push([path, b])
}

export function isEmpty(d: Diff): boolean {
  return d.set.length === 0 && d.del.length === 0
}

/** `base` with `d` applied; `base` itself is not changed. */
export function apply(base: unknown, d: Diff): unknown {
  let root: unknown = structuredClone(base)
  for (const [path, value] of d.set) {
    if (path.length === 0) {
      root = structuredClone(value)
      continue
    }
    const parent = reach(root, path.slice(0, -1))
    const key = path.at(-1)
    if (Array.isArray(parent) && typeof key === 'number' && Object.hasOwn(parent, key)) {
      parent[key] = structuredClone(value)
    } else if (isObject(parent) && typeof key === 'string') {
      // JSON keys are data, including keys otherwise handled by inherited setters.
      Object.defineProperty(parent, key, {
        value: structuredClone(value),
        enumerable: true,
        writable: true,
        configurable: true,
      })
    }
  }
  for (const path of d.del) {
    const parent = reach(root, path.slice(0, -1))
    const key = path.at(-1)
    if (isObject(parent) && typeof key === 'string') delete parent[key]
  }
  return root
}

function reach(root: unknown, path: Path): unknown {
  let at: unknown = root
  for (const k of path) {
    if (typeof at !== 'object' || at === null || !Object.hasOwn(at, k)) return undefined
    if (Array.isArray(at) !== (typeof k === 'number')) return undefined
    at = (at as Record<string | number, unknown>)[k]
  }
  return typeof at === 'object' && at !== null ? at : undefined
}
