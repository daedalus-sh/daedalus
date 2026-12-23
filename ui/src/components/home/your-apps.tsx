import { Link } from '@tanstack/react-router'
import { AppWindow } from 'lucide-react'
import { useState } from 'react'
import type { AppListData } from '../../lib/apps/replies'
import { ownerTo } from '../../lib/home'
import { FEW, type Tile, tilesOf } from '../../lib/home-tiles'
import type { ModuleSwitch } from '../../lib/module-switch'
import { OutIcon } from '../out-icon'
import { useModules } from '../tab-status'
import { Dot, Section } from '../viz'
import { useVerdict } from './reads'
import { Face } from './rows'

const TILE =
  'relative flex h-[60px] min-w-0 items-center gap-3 max-rail:gap-2.5 rounded-xl bg-raised p-2.5 pr-3.5 text-body text-foreground no-underline hover:bg-lifted hover:no-underline'

export function YourApps({ list, switches }: { list: AppListData; switches: ModuleSwitch[] }) {
  const modules = useModules()
  const { value: verdict } = useVerdict()
  const [all, setAll] = useState(false)
  const tiles = tilesOf(list.apps, switches, verdict, modules)
  return (
    <Section
      title="Your apps"
      place="home#Your apps"
      aside={
        tiles.length > FEW && (
          <button
            type="button"
            aria-expanded={all}
            onClick={() => setAll(!all)}
            className="relative cursor-pointer border-0 bg-transparent p-0 font-medium text-muted-foreground text-ui before:absolute before:-inset-x-2 before:-inset-y-3 hover:text-foreground"
          >
            {all ? 'Show fewer' : `${String(FEW)} of ${String(tiles.length)}, Show all`}
          </button>
        )
      }
    >
      <ul className="m-0 grid list-none grid-cols-4 gap-2.5 p-0 @max-[56rem]/page:grid-cols-3 @max-[40rem]/page:grid-cols-2 @max-[40rem]/page:gap-2">
        {(all ? tiles : tiles.slice(0, FEW)).map((t) => (
          <li key={`${t.owner.kind} ${t.owner.id}`} className="min-w-0">
            <AppTile tile={t} />
          </li>
        ))}
      </ul>
    </Section>
  )
}

/** It opens the app itself; one that is down or off opens its page here. */
function AppTile({ tile: { owner, href, down } }: { tile: Tile }) {
  const modules = useModules()
  const face = (
    <>
      <Face owner={owner} icon={AppWindow} size={40} />
      <span className="min-w-0 flex-1">
        <b className="block truncate font-semibold">{owner.name}</b>
        {down && (
          <span className="flex items-center gap-2 text-muted-foreground text-note">
            <Dot state="bad" />
            Down
          </span>
        )}
      </span>
    </>
  )
  const here = ownerTo(owner, modules)
  if ((href === null || down) && here !== null)
    return (
      <Link {...here} className={TILE}>
        {face}
      </Link>
    )
  return (
    <a href={href ?? '/'} target="_blank" rel="noreferrer" className={TILE}>
      {face}
      <OutIcon className="max-rail:absolute max-rail:top-2 max-rail:right-2 max-rail:size-3.5" />
    </a>
  )
}
