import { type Item, type Place, placeOf } from '../../lib/places'
import type { RailBadges } from '../../lib/rail-badge'
import type { PlaceDots } from './bar'

/** One thing that needs a look, and where it is looked at. */
export type Problem = { id: string; tone: 'warn' | 'bad'; label: string; place: Place; item: Item }

/** The badges that are not fine, the failed ones first. A badge is filed by category or by page. */
export function problemsOf(badges: RailBadges | null): Problem[] {
  return Object.entries(badges ?? {})
    .flatMap(([id, b]): Problem[] => {
      if (b === undefined || (b.tone !== 'warn' && b.tone !== 'bad')) return []
      const [place, item] = placeOf(id)
      return [{ id, tone: b.tone, label: b.label, place, item }]
    })
    .sort((a, b) => Number(b.tone === 'bad') - Number(a.tone === 'bad'))
}

export function placeDots(badges: RailBadges | null): PlaceDots {
  const dots: PlaceDots = {}
  for (const p of problemsOf(badges)) dots[p.place.id] ??= { tone: p.tone, label: p.label }
  return dots
}
