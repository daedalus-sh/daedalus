// Riot's item catalogue for the patch the client runs, from Data Dragon (the
// public CDN Riot publishes it on): prices, recipes and tags, which the live
// game's API does not carry. Fetched once per patch and language and kept in
// memory; a fetch that fails answers null and the readers do without — the
// brief still stands, it only cannot do the shop's sums.

import { type Catalogue, parseCatalogue } from '../../lib/league/items'
import type { Worth } from '../../lib/league/summary'

const CDN = 'https://ddragon.leagueoflegends.com'
const TIMEOUT_MS = 5_000
/** How long a failed fetch is not tried again. */
const RETRY_MS = 60_000

type Slot = {
  versions: { at: number; list: string[] } | null
  cats: Map<string, Catalogue>
  failedAt: number
}
const SLOT = Symbol.for('daedalus.league.catalogue')
const holder = globalThis as unknown as Record<symbol, Slot | undefined>
function slot(): Slot {
  let s = holder[SLOT]
  if (s === undefined) {
    s = { versions: null, cats: new Map(), failedAt: 0 }
    holder[SLOT] = s
  }
  return s
}

async function json(url: string): Promise<unknown> {
  const res = await fetch(url, { signal: AbortSignal.timeout(TIMEOUT_MS) })
  if (!res.ok) throw new Error(`${url}: ${String(res.status)}`)
  return res.json()
}

/** Data Dragon's version for a client patch ("16.23" → "16.23.1"); the newest without one. */
async function versionOf(patch: string | null): Promise<string | null> {
  const s = slot()
  if (s.versions === null || Date.now() - s.versions.at > 6 * 3_600_000) {
    const list = await json(`${CDN}/api/versions.json`)
    if (!Array.isArray(list)) return null
    s.versions = { at: Date.now(), list: list.filter((v) => typeof v === 'string') }
  }
  const list = s.versions.list
  return (
    (patch === null ? undefined : list.find((v) => v.startsWith(`${patch}.`))) ?? list[0] ?? null
  )
}

/**
 * The catalogue for `patch` in `locale` (the client's, so names match what
 * the game shows) — null when Data Dragon did not answer.
 */
export async function catalogue(patch: string | null, locale = 'en_US'): Promise<Catalogue | null> {
  const s = slot()
  if (Date.now() - s.failedAt < RETRY_MS) return null
  try {
    const version = await versionOf(patch)
    if (version === null) return null
    const key = `${version} ${locale}`
    let cat = s.cats.get(key)
    if (cat === undefined) {
      cat = parseCatalogue(await json(`${CDN}/cdn/${version}/data/${locale}/item.json`))
      if (cat.size === 0) return null
      s.cats.set(key, cat)
    }
    return cat
  } catch (err) {
    s.failedAt = Date.now()
    console.warn(`league: the item catalogue was not fetched: ${String(err)}`)
    return null
  }
}

/** What each item costs in full, for lib/league/summary.ts; undefined without the catalogue. */
export async function worthOf(patch: string | null = null): Promise<Worth | undefined> {
  const cat = await catalogue(patch)
  return cat === null ? undefined : (id) => cat.get(id)?.total
}
