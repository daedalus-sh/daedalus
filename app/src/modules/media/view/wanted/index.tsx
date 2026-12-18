import type { PageOption } from '../../../../lib/modules/pages'
import { ArrPage } from './arr'
import { RecyclarrPage } from './recyclarr'
import type { Wanted } from './shared'

/* ── Wanted: Seerr, Sonarr, Radarr, Recyclarr, Bazarr ─────────────────── */

/**
 * A place on the switch for a service its own module's page draws (D19): the
 * page offers the same value and takes the place over. Never shown from here,
 * so a box without that module offers nothing for it.
 */
const placeOf = (value: string, label: string): PageOption<Wanted> => ({
  value,
  label,
  shown: () => false,
})

// Seerr first: it is where a title enters the system, and the rest are what
// happens to it afterwards, in the order the work flows. The boards draw the
// switch from these (lib/modules/tabs.ts `withOptions`).
export const WANTED_OPTIONS: readonly PageOption<Wanted>[] = [
  placeOf('seerr', 'Seerr'),
  { value: 'sonarr', label: 'Sonarr', dot: (d) => d.sonarr.version !== null },
  { value: 'radarr', label: 'Radarr', dot: (d) => d.radarr.version !== null },
  // Recyclarr sits with the two it configures rather than with the
  // cleaners. Its dot is its last run, not its reachability — it is
  // not a running process between runs, so there is nothing to reach.
  {
    value: 'recyclarr',
    label: 'Recyclarr',
    dot: (d) => (d.recyclarr.lastRun === null ? null : d.recyclarr.lastRun.ok),
  },
  placeOf('bazarr', 'Bazarr'),
]

export function WantedView({ d, option }: { d: Wanted; option?: string }) {
  return option === 'recyclarr' ? (
    <RecyclarrPage d={d.recyclarr} />
  ) : (
    <ArrPage d={option === 'radarr' ? d.radarr : d.sonarr} />
  )
}
