import { Link } from '@tanstack/react-router'
import { ChevronRightIcon } from 'lucide-react'
import { useState } from 'react'
import type { ModuleSwitch } from '../../lib/module-switch'
import { type Shelf, shelves, stateOf } from '../../lib/modules/catalog'
import type { Catalog } from '../../lib/operation-types'
import { PLATFORM_ICONS } from '../apps/platform-icons'
import { elsewhere, says as stands } from '../placed/says'
import { usePlaced } from '../placed/use-placed'
import { EMPTY, TILE } from '../tokens'

import { Section } from '../viz'
import { Count } from '../viz/stats'
import { EntryPanel } from './panel'
import { EntryTile } from './tile'
import { lineOf, tileSays } from './words'

const GRID =
  'm-0 grid list-none grid-cols-4 gap-2.5 p-0 @max-[80rem]/page:grid-cols-3 @max-[54rem]/page:grid-cols-2 @max-[34rem]/page:grid-cols-1'

/** What can be added: an app you made, or something ready; and what is here already. */
export function CatalogPage({
  catalog,
  switches,
  q,
}: {
  catalog: Catalog | null
  switches: ModuleSwitch[]
  /** What is looked for, from the title line. */
  q: string
}) {
  const [open, setOpen] = useState<string | null>(null)
  const asked = q.trim().toLowerCase()
  const all = catalog === null ? null : shelves(catalog)
  const met = (s: Shelf) =>
    asked === '' || `${s.id} ${s.entry.name} ${lineOf(s)}`.toLowerCase().includes(asked)
  const here = (s: Shelf) => stateOf(s.id, s.entry, switches).running
  const { placed } = usePlaced()
  const away = (s: Shelf) => placed.find((p) => p.app === s.id && elsewhere(p))
  const apps = all?.apps.filter(met) ?? []
  const connectors = all?.connectors.filter(met) ?? []
  const parts = [
    { title: 'Ready to use', of: apps.filter((s) => !here(s) && !away(s)) },
    { title: 'On your other computers', of: apps.filter((s) => !here(s) && away(s)) },
    { title: 'For Claude', of: connectors.filter((s) => !here(s)) },
    { title: 'Together', of: all?.packages.filter(met) ?? [] },
    { title: 'Here already', of: apps.filter(here) },
    { title: 'Claude uses already', of: connectors.filter(here) },
  ].filter((p) => p.of.length > 0)
  const opened = open === null ? undefined : catalog?.entries[open]

  return (
    <div className="flex flex-col gap-11 pb-24">
      <div className={GRID}>
        <Link to="/apps/new" className={TILE}>
          <span className="grid size-10 flex-none place-items-center [&_svg]:size-6">
            {PLATFORM_ICONS['GitHub Pages']}
          </span>
          <span className="min-w-0 flex-1">
            <b className="block font-semibold text-body">An app you made</b>
            <span className="block truncate text-muted-foreground text-ui">
              From your code on GitHub
            </span>
          </span>
          <ChevronRightIcon className="size-4 flex-none text-faint" />
        </Link>
      </div>
      {all === null ? (
        <p className={EMPTY}>What can be added could not be read now.</p>
      ) : parts.length === 0 ? (
        <p className={EMPTY}>Nothing called “{q.trim()}”.</p>
      ) : (
        parts.map((p) => (
          <Section
            key={p.title}
            title={
              <>
                {p.title}
                <Count n={p.of.length} />
              </>
            }
          >
            <ul className={GRID}>
              {p.of.map((s) => {
                const on = away(s)
                const at = on && stands(on)
                return (
                  <EntryTile
                    key={s.id}
                    s={s}
                    line={lineOf(s)}
                    says={
                      at === undefined
                        ? tileSays(s, switches)
                        : {
                            dot: at.dot === 'ok' || at.dot === 'off' ? null : at.dot,
                            says: at.words,
                          }
                    }
                    onOpen={() => setOpen(s.id)}
                  />
                )
              })}
            </ul>
          </Section>
        ))
      )}
      {catalog !== null && (
        <EntryPanel
          shelf={open === null || opened === undefined ? null : { id: open, entry: opened }}
          catalog={catalog}
          switches={switches}
          away={placed.find((p) => p.app === open && elsewhere(p)) ?? null}
          onClose={() => setOpen(null)}
        />
      )}
    </div>
  )
}
