import type { PageOption } from '../../../../lib/modules/pages'
import { ArrPage } from './arr'
import { BazarrPage } from './bazarr'
import { RecyclarrPage } from './recyclarr'
import { SeerrPage } from './seerr'
import type { Wanted } from './shared'

/* ── Wanted: Seerr, Sonarr, Radarr, Recyclarr, Bazarr ─────────────────── */

// Seerr first: it is where a title enters the system, and the rest are what
// happens to it afterwards, in the order the work flows. The boards draw the
// switch from these (lib/modules/tabs.ts `withOptions`); a module page that
// offers one of them draws it instead, here in the same place.
export const WANTED_OPTIONS: readonly PageOption<Wanted>[] = [
  { value: 'seerr', label: 'Seerr', dot: (d) => d.seerr.version !== null },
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
  { value: 'bazarr', label: 'Bazarr', dot: (d) => d.bazarr.version !== null },
]

export function WantedView({ d, option = 'seerr' }: { d: Wanted; option?: string }) {
  return option === 'seerr' ? (
    <SeerrPage d={d.seerr} />
  ) : option === 'recyclarr' ? (
    <RecyclarrPage d={d.recyclarr} />
  ) : option === 'bazarr' ? (
    <BazarrPage d={d.bazarr} />
  ) : (
    <ArrPage d={option === 'sonarr' ? d.sonarr : d.radarr} />
  )
}
