import { APPLE } from './apple'
import { CATALOG, type Part, type PartKind, type Photo } from './catalog'
import type { ChosenKind, KeptParts } from './kept'

// Every part there is: the ones the app ships, and over them what the person said and showed.

const SHIPPED: readonly Part[] = [...CATALOG, ...APPLE]

/** What a machine's own name for a part must have for it to be told apart by. */
const LEAST = 3
const MOST = 120
/** What a machine calls it, as a part keeps it. */
export const namedBy = (said: string | null | undefined): string[] => {
  const s = (said ?? '').trim().slice(0, MOST).trim()
  return s.length < LEAST ? [] : [s]
}

export type Parts = {
  byId(id: string | null | undefined): Part | null
  ofKind(kind: PartKind): Part[]
  /**
   * The part a machine names. The person's own comes first, then the one named most exactly. Of a
   * machine that comes in colours, the chosen one, or the first when none was.
   */
  matching(kind: PartKind, said: string | null | undefined, finish?: string | null): Part | null
  /** The colours a machine comes in. */
  colours(model: string | null | undefined): Part[]
  /** What the server is built of, of the kinds nothing in it reports. */
  server(kind: ChosenKind): Part | null
  /** Whether the person said something of it, and whether they gave its picture. */
  own(id: string): { said: boolean; picture: boolean }
}

export function partsOver(kept: KeptParts | null, pictureOf: (route: string) => string): Parts {
  const pictures = kept?.pictures ?? {}
  const said = new Map((kept?.parts ?? []).map((p) => [p.id, p]))
  const photo = (id: string): Photo | null => {
    const p = pictures[id]
    return p === undefined
      ? null
      : { src: pictureOf(`part-picture/${id}?v=${p.v}`), width: p.width, height: p.height }
  }
  const shipped = SHIPPED.map((p) => {
    const over = said.get(p.id)
    return { ...p, ...over, photo: photo(p.id) ?? p.photo }
  })
  const ids = new Set(shipped.map((p) => p.id))
  const added: Part[] = [...said.values()]
    .filter((p) => !ids.has(p.id))
    .map((p) => ({ ...p, photo: photo(p.id) }))
  const all = [...added, ...shipped]
  const byId = new Map(all.map((p) => [p.id, p]))

  const naming = (of: readonly Part[], kind: PartKind, name: string): Part[] => {
    const low = name.trim().toLowerCase()
    if (low === '') return []
    // How much of the name each one knows. "Mac15,1" is not "Mac15,14".
    const known = (p: Part) =>
      Math.max(
        0,
        ...(p.match ?? [])
          .map((m) => m.toLowerCase())
          .filter((m) => (kind === 'machine' ? low === m : low.includes(m)))
          .map((m) => m.length),
      )
    const hits = of
      .filter((p) => p.kind === kind)
      .map((p) => ({ p, n: known(p) }))
      .filter((h) => h.n > 0)
    const best = Math.max(0, ...hits.map((h) => h.n))
    return hits.filter((h) => h.n === best).map((h) => h.p)
  }
  const matches = (kind: PartKind, name: string | null | undefined): Part[] => {
    const mine = naming(added, kind, name ?? '')
    return mine.length > 0 ? mine : naming(shipped, kind, name ?? '')
  }
  return {
    byId: (id) => byId.get(id ?? '') ?? null,
    ofKind: (kind) => all.filter((p) => p.kind === kind),
    matching: (kind, name, finish) => {
      const hits = matches(kind, name)
      return hits.find((p) => finish != null && p.finish?.id === finish) ?? hits[0] ?? null
    },
    colours: (model) => matches('machine', model).filter((p) => p.finish !== undefined),
    server: (kind) => byId.get(kept?.server[kind] ?? '') ?? null,
    own: (id) => ({ said: said.has(id), picture: pictures[id] !== undefined }),
  }
}
