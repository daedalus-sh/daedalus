// The item shop's arithmetic, over Riot's own catalogue (Data Dragon's
// item.json, fetched by core/league/catalogue.ts): what an item costs a
// player who already holds some of its parts, which finished items the parts
// in a bag lead to, and what a set of items says about the damage and the
// defences behind it. Pure.

type J = Record<string, unknown>
const o = (v: unknown): J =>
  typeof v === 'object' && v !== null && !Array.isArray(v) ? (v as J) : {}
const ids = (v: unknown): number[] =>
  Array.isArray(v) ? v.map((x) => Number(x)).filter((x) => Number.isFinite(x)) : []

export type Item = {
  id: number
  name: string
  total: number
  from: number[]
  into: number[]
  tags: string[]
}

export type Catalogue = Map<number, Item>

/** Summoner's Rift's purchasable items out of an item.json. */
export function parseCatalogue(json: unknown): Catalogue {
  const out: Catalogue = new Map()
  for (const [key, v] of Object.entries(o(o(json).data))) {
    const it = o(v)
    const gold = o(it.gold)
    const id = Number(key)
    if (!Number.isFinite(id) || gold.purchasable !== true || o(it.maps)['11'] !== true) continue
    if (typeof it.name !== 'string' || typeof gold.total !== 'number') continue
    out.set(id, {
      id,
      name: it.name.replace(/<[^>]+>/g, ''),
      total: gold.total,
      from: ids(it.from),
      into: ids(it.into),
      tags: Array.isArray(it.tags) ? it.tags.filter((t) => typeof t === 'string') : [],
    })
  }
  return out
}

/** What `id` costs someone holding `owned`: each held part is spent once. */
export function remaining(cat: Catalogue, id: number, owned: number[]): number {
  const pool = [...owned]
  const cost = (item: number): number => {
    const at = pool.indexOf(item)
    if (at >= 0) {
      pool.splice(at, 1)
      return 0
    }
    const it = cat.get(item)
    if (it === undefined) return 0
    const parts = it.from.filter((p) => cat.has(p))
    const recipe = it.total - parts.reduce((t, p) => t + (cat.get(p)?.total ?? 0), 0)
    return Math.max(0, recipe) + parts.reduce((t, p) => t + cost(p), 0)
  }
  return cost(id)
}

export type Path = { item: string; id: number; total: number; left: number; affordable: boolean }

/** The finished items the parts in a bag build into, the nearest first. */
export function openPaths(cat: Catalogue, owned: number[], gold: number, limit = 8): Path[] {
  const finals = new Set<number>()
  const climb = (id: number, depth: number) => {
    const it = cat.get(id)
    if (it === undefined || depth > 4) return
    const up = it.into.filter((x) => cat.has(x))
    if (up.length === 0) {
      if (depth > 0) finals.add(id)
      return
    }
    for (const x of up) climb(x, depth + 1)
  }
  for (const id of new Set(owned)) climb(id, 0)
  return (
    [...finals]
      .filter((id) => !owned.includes(id))
      .map((id) => {
        const it = cat.get(id) as Item
        const left = remaining(cat, id, owned)
        return { item: it.name, id, total: it.total, left, affordable: left <= gold }
      })
      // Nothing left to pay is an upgrade the shop does not sell (the boots a feat grants).
      .filter((p) => p.left > 0)
      .sort((a, b) => a.left - b.left)
      .slice(0, limit)
  )
}

/** One item for one bag: its price, its parts, what is left to pay. */
export function quote(cat: Catalogue, it: Item, owned: number[], gold: number) {
  const left = remaining(cat, it.id, owned)
  return {
    item: it.name,
    id: it.id,
    total: it.total,
    left,
    affordable: left <= gold,
    parts: it.from.flatMap((p) => {
      const part = cat.get(p)
      return part === undefined
        ? []
        : [{ item: part.name, total: part.total, have: owned.includes(p) }]
    }),
    buildsInto: it.into.flatMap((p) => cat.get(p)?.name ?? []),
    tags: it.tags,
  }
}

/** An item by its id or by (part of) its name, the closest name first. */
export function findItem(cats: Catalogue[], query: string): Item | null {
  const asId = Number(query)
  const q = query.trim().toLowerCase()
  let best: Item | null = null
  for (const cat of cats) {
    if (Number.isFinite(asId) && cat.has(asId)) return cat.get(asId) as Item
    for (const it of cat.values()) {
      const name = it.name.toLowerCase()
      if (name === q) return it
      if (name.includes(q) && (best === null || it.name.length < best.name.length)) best = it
    }
  }
  return best
}

export type Mix = {
  /** Gold in items that add attack damage, crit or attack speed. */
  physical: number
  /** Gold in items that add ability power. */
  magic: number
  armor: number
  magicResist: number
  health: number
}

/** Where the gold in a set of items went, by what the items give. */
export function mix(cat: Catalogue, items: { id: number; count: number }[]): Mix {
  const m: Mix = { physical: 0, magic: 0, armor: 0, magicResist: 0, health: 0 }
  for (const { id, count } of items) {
    const it = cat.get(id)
    if (it === undefined) continue
    const g = it.total * count
    const has = (t: string) => it.tags.includes(t)
    if (has('Damage') || has('CriticalStrike') || has('AttackSpeed')) m.physical += g
    if (has('SpellDamage')) m.magic += g
    if (has('Armor')) m.armor += g
    if (has('SpellBlock')) m.magicResist += g
    if (has('Health')) m.health += g
  }
  return m
}

/** "physical", "magic" or "mixed", by where a bag's damage gold went; null with none. */
export function damageKind(m: Mix): 'physical' | 'magic' | 'mixed' | null {
  const all = m.physical + m.magic
  if (all === 0) return null
  if (m.physical >= all * 0.7) return 'physical'
  if (m.magic >= all * 0.7) return 'magic'
  return 'mixed'
}
