import { Link } from '@tanstack/react-router'
import { ChevronRightIcon, SearchIcon } from 'lucide-react'
import { useState } from 'react'
import type { ModuleSwitch } from '../../lib/module-switch'
import { type Shelf, shelves, stateOf } from '../../lib/modules/catalog'
import type { Catalog } from '../../lib/operation-types'
import { useSite } from '../../lib/site-context'
import { PLATFORM_ICONS } from '../apps/platform-icons'
import { EMPTY } from '../tokens'
import { Input } from '../ui/input'
import { Section } from '../viz'
import { EntryPanel } from './panel'
import { EntryTile } from './tile'
import { lineOf, tileSays } from './words'

const GRID =
  'm-0 grid list-none grid-cols-4 gap-2.5 p-0 @max-[56rem]/page:grid-cols-3 @max-[40rem]/page:grid-cols-2 @max-[30rem]/page:grid-cols-1'

/** What can be added: an app you made, or something ready; and what is here already. */
export function CatalogPage({
  catalog,
  switches,
}: {
  catalog: Catalog | null
  switches: ModuleSwitch[]
}) {
  const [q, setQ] = useState('')
  const [open, setOpen] = useState<string | null>(null)
  const site = useSite()
  const asked = q.trim().toLowerCase()
  const all = catalog === null ? null : shelves(catalog)
  const met = (s: Shelf) =>
    asked === '' || `${s.id} ${s.entry.name} ${lineOf(s)}`.toLowerCase().includes(asked)
  const here = (s: Shelf) => stateOf(s.id, s.entry, switches).running
  const apps = all?.apps.filter(met) ?? []
  const connectors = all?.connectors.filter(met) ?? []
  const parts = [
    { title: 'Ready to use', of: apps.filter((s) => !here(s)) },
    { title: 'For Claude', of: connectors.filter((s) => !here(s)) },
    { title: 'Together', of: all?.packages.filter(met) ?? [] },
    { title: 'Here already', of: apps.filter(here) },
    { title: 'Claude uses already', of: connectors.filter(here) },
  ].filter((p) => p.of.length > 0)
  const opened = open === null ? undefined : catalog?.entries[open]

  return (
    <div className="flex flex-col gap-11 pb-24">
      <div className="grid grid-cols-2 items-center gap-4 @max-[40rem]/page:grid-cols-1">
        <Link
          to="/apps/new"
          className="flex min-h-20 items-center gap-4 rounded-xl bg-raised px-5 text-foreground no-underline hover:bg-lifted hover:no-underline"
        >
          <span className="[&_svg]:size-6">{PLATFORM_ICONS['GitHub Pages']}</span>
          <span className="min-w-0 flex-1">
            <b className="block font-semibold text-body">An app you made</b>
            <span className="block truncate text-muted-foreground text-ui">
              From one of {site.owner}’s repositories on GitHub
            </span>
          </span>
          <ChevronRightIcon className="size-4" />
        </Link>
        <span className="relative">
          <SearchIcon
            aria-hidden="true"
            className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-muted-foreground"
          />
          <Input
            type="search"
            className="rounded-full bg-raised pl-9 shadow-none"
            placeholder="Find something ready"
            aria-label="Find something ready"
            value={q}
            onChange={(e) => setQ(e.target.value)}
          />
        </span>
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
                {p.title}{' '}
                <span className="ml-1 font-normal text-body text-muted-foreground">
                  {String(p.of.length)}
                </span>
              </>
            }
          >
            <ul className={GRID}>
              {p.of.map((s) => (
                <EntryTile
                  key={s.id}
                  s={s}
                  line={lineOf(s)}
                  says={tileSays(s, switches)}
                  onOpen={() => setOpen(s.id)}
                />
              ))}
            </ul>
          </Section>
        ))
      )}
      {catalog !== null && (
        <EntryPanel
          shelf={open === null || opened === undefined ? null : { id: open, entry: opened }}
          catalog={catalog}
          switches={switches}
          onClose={() => setOpen(null)}
        />
      )}
    </div>
  )
}
