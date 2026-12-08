// The game's ids as names and costs (lib/aoe/names.ts), from two community
// datasets on GitHub: fetched once and kept in memory for a day. A fetch that
// fails answers the names without that half and is tried again a minute
// later; the page then shows ids, and nothing is lost.
//
// Over them lie the names the player taught (aoe_names): an id neither
// dataset knows is shown as "tech 906" until someone says what it is
// (teach(), from the page or the aoe.name tool), and from then on as that,
// in every game, old ones included. A taught name wins over a fetched one.

import { NAME_KINDS, type NameKind, type Names, NO_NAMES } from '../../lib/aoe/analysis'
import { parseNames } from '../../lib/aoe/names'

const RAW = 'https://raw.githubusercontent.com/SiegeEngineers'
const REFERENCE = `${RAW}/aoc-reference-data/master/data/datasets/100.json`
const TREE = `${RAW}/aoe2techtree/master/data/data.json`
const STRINGS = `${RAW}/aoe2techtree/master/data/locales/en/strings.json`
const TIMEOUT_MS = 8_000
const KEEP_MS = 24 * 3_600_000
const RETRY_MS = 60_000

type Taught = Map<string, string>
type Slot = {
  names: Names
  at: number
  whole: boolean
  loading: Promise<Names> | null
  taught: Promise<Taught> | null
}
const SLOT = Symbol.for('daedalus.aoe.catalogue')
const holder = globalThis as unknown as Record<symbol, Slot | undefined>
function slot(): Slot {
  let s = holder[SLOT]
  if (s === undefined) {
    s = { names: NO_NAMES, at: 0, whole: false, loading: null, taught: null }
    holder[SLOT] = s
  }
  return s
}

async function json(url: string): Promise<unknown> {
  try {
    const res = await fetch(url, { signal: AbortSignal.timeout(TIMEOUT_MS) })
    if (!res.ok) throw new Error(String(res.status))
    return await res.json()
  } catch (err) {
    console.warn(`aoe: ${url} was not fetched: ${String(err)}`)
    return null
  }
}

async function fetched(): Promise<Names> {
  const s = slot()
  const age = Date.now() - s.at
  if (s.at !== 0 && age < (s.whole ? KEEP_MS : RETRY_MS)) return s.names
  s.loading ??= (async () => {
    const [reference, tree, strings] = await Promise.all([
      json(REFERENCE),
      json(TREE),
      json(STRINGS),
    ])
    // A half that failed keeps what an earlier fetch gave.
    if (reference !== null || tree !== null || s.at === 0) {
      s.names = parseNames(reference, tree, strings)
      s.whole = reference !== null && tree !== null
    }
    s.at = Date.now()
    s.loading = null
    return s.names
  })()
  return s.loading
}

const keyOf = (kind: NameKind, id: number) => `${kind} ${String(id)}`

async function taught(): Promise<Taught> {
  const s = slot()
  s.taught ??= (async () => {
    const { taughtNames } = await import('../../lib/repo/aoe')
    return new Map((await taughtNames()).map((r) => [`${r.kind} ${String(r.id)}`, r.name]))
  })().catch((err: unknown) => {
    // The table not answering leaves the datasets' names; asked again next time.
    console.warn(`aoe: taught names were not read: ${String(err)}`)
    s.taught = null
    return new Map<string, string>()
  })
  return s.taught
}

/** Every id the game uses, by name: what the player taught, then the datasets. */
export async function names(): Promise<Names> {
  const [base, mine] = await Promise.all([fetched(), taught()])
  if (mine.size === 0) return base
  const over = (kind: NameKind) => (id: number) => mine.get(keyOf(kind, id)) ?? base[kind](id)
  return {
    ...base,
    ...(Object.fromEntries(NAME_KINDS.map((k) => [k, over(k)])) as Pick<Names, NameKind>),
  }
}

/** Say what an id is (an empty name forgets it); every reading after uses it. */
export async function teach(kind: NameKind, id: number, name: string): Promise<void> {
  const { putName } = await import('../../lib/repo/aoe')
  await putName(kind, id, name.trim())
  slot().taught = null
}

/** The names taught so far, newest first. */
export async function taughtList() {
  const { taughtNames } = await import('../../lib/repo/aoe')
  return (await taughtNames())
    .sort((a, b) => b.at.getTime() - a.at.getTime())
    .map((r) => ({ kind: r.kind, id: r.id, name: r.name, at: r.at.toISOString() }))
}
