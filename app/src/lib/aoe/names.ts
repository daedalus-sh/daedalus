// The game's ids as names and costs, from two community datasets the
// caller fetched (core/aoe/catalogue.ts): SiegeEngineers' reference data
// (every id's English name) and their tech tree (what each thing costs and
// how long it takes). Pure: the parsing only.

import type { Names } from './analysis'

type Rec = Record<string, unknown>
const rec = (v: unknown): Rec => (typeof v === 'object' && v !== null ? (v as Rec) : {})
const text = (v: unknown): string | undefined => {
  if (typeof v === 'string') return v
  const name = rec(v).name
  return typeof name === 'string' ? name : undefined
}
const n = (v: unknown): number => (typeof v === 'number' && Number.isFinite(v) ? v : 0)

/**
 * `reference` is aoc-reference-data's `datasets/100.json`, `tree` is
 * aoe2techtree's `data/data.json` and `strings` its English strings; any may
 * be null (names or costs then miss). The tree names what the reference
 * data has not caught up with yet: its strings are keyed by the game's
 * string id plus 9000.
 */
export function parseNames(reference: unknown, tree: unknown, strings: unknown = null): Names {
  const ref = rec(reference)
  const objects = rec(ref.objects)
  const techs = rec(ref.technologies)
  const civs = rec(ref.civilizations)
  const maps = rec(ref.maps)
  const terrain = rec(ref.terrain)
  const data = rec(rec(tree).data)
  const groups = { unit: rec(data.Unit), building: rec(data.Building), tech: rec(data.Tech) }
  const words = rec(strings)
  const fromTree = (group: Rec, id: number): string | undefined => {
    const sid = rec(group[String(id)]).LanguageNameId
    return typeof sid === 'number' ? text(words[String(sid + 9000)]) : undefined
  }
  return {
    unit: (id) => text(objects[String(id)]) ?? fromTree(groups.unit, id),
    building: (id) => text(objects[String(id)]) ?? fromTree(groups.building, id),
    tech: (id) => text(techs[String(id)]) ?? fromTree(groups.tech, id),
    civ: (id) => text(civs[String(id)]),
    map: (id) => text(maps[String(id)]),
    terrain: (id) => {
      const level = rec(rec(terrain[String(id)]).colors).level
      return typeof level === 'string' ? level : undefined
    },
    cost: (kind, id) => {
      const row = groups[kind][String(id)]
      if (row === undefined) return undefined
      const r = rec(row)
      const c = rec(r.Cost)
      return {
        food: n(c.Food),
        wood: n(c.Wood),
        gold: n(c.Gold),
        stone: n(c.Stone),
        seconds: n(kind === 'tech' ? r.ResearchTime : r.TrainTime),
      }
    },
  }
}
