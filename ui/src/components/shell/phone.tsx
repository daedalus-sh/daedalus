import { Link } from '@tanstack/react-router'
import { ChevronLeft, Search } from 'lucide-react'
import { useEffect, useState } from 'react'
import type { Account } from '../../core/settings/types'
import { cn } from '../../lib/cn'
import type { PlaceDots } from '../../lib/home'
import type { ModuleManifest } from '../../lib/modules/manifest'
import { PLACES } from '../../lib/places'
import type { ThemeChoice } from '../../lib/theme'
import { AccountMenu } from '../account-menu'
import { Dot } from '../viz'
import { type Open, rootOf } from './open'

// The frame on a phone: the four places at the bottom, and on top the way back with the page's name
// once its title has scrolled away. A place's own page has Search and the person beside its title.

const ROUND =
  'grid size-10 flex-none cursor-pointer place-items-center rounded-full border-0 bg-raised p-0 text-foreground active:bg-press relative after:absolute after:-inset-0.5'

export function PhoneTop({
  open,
  alone,
  account,
  theme,
  onSearch,
}: {
  open: Open
  alone: boolean
  account: Promise<Account | null>
  theme: ThemeChoice
  onSearch: () => void
}) {
  const past = usePast(44)
  const up = open.up.at(-1)
  if (up === undefined)
    return alone ? null : (
      <div className="absolute top-[calc(16px+var(--inset-top))] right-[calc(20px+env(safe-area-inset-right))] z-10 hidden gap-2 max-rail:flex">
        <button type="button" className={ROUND} aria-label="Search" onClick={onSearch}>
          <Search className="size-[18px]" />
        </button>
        <AccountMenu
          account={account}
          theme={theme}
          triggerClassName={ROUND}
          labelClassName="hidden"
          below
        />
      </div>
    )
  return (
    <div
      data-phone-bar=""
      className={cn(
        'sticky top-0 z-20 hidden grid-cols-[1fr_auto_1fr] items-center gap-2 px-2.5 pt-(--inset-top) max-rail:grid',
        'h-[calc(48px+var(--inset-top))] bg-background/88 backdrop-blur-xl transition-shadow duration-150',
        past && 'shadow-[0_1px_0_var(--border)]',
      )}
    >
      <Link
        {...up.to}
        activeProps={{}}
        className={cn(
          'flex h-11 min-w-0 items-center gap-0.5 justify-self-start pr-2 text-state font-medium text-muted-foreground no-underline transition-colors duration-[120ms] hover:no-underline active:text-foreground',
          // The whole name while it stands alone, its own third once the title is beside it.
          past && 'max-w-full',
        )}
      >
        <ChevronLeft className="size-[22px] flex-none" />
        <span className="truncate">{up.label}</span>
      </Link>
      <b
        aria-hidden="true"
        className={cn(
          'max-w-[46vw] truncate text-state font-bold transition-[opacity,translate] duration-150',
          !past && 'translate-y-1 opacity-0',
        )}
      >
        {open.title}
      </b>
    </div>
  )
}

export function PhonePlaces({
  open,
  modules,
  dots,
}: {
  open: Open
  modules: readonly ModuleManifest[]
  dots: PlaceDots
}) {
  return (
    <nav
      aria-label="Places"
      data-place="frame/bar#Phone"
      className="fixed inset-x-0 bottom-0 z-20 hidden border-border border-t bg-background/88 px-2 pt-[7px] pb-[max(8px,env(safe-area-inset-bottom))] backdrop-blur-xl max-rail:flex"
    >
      {PLACES.map((p) => {
        const here = p === open.place && !open.lost
        const dot = dots[p.id]
        return (
          <Link
            key={p.id}
            {...rootOf(p, modules).to}
            activeProps={{}}
            aria-current={here ? 'page' : undefined}
            className={cn(
              'flex h-[46px] flex-1 flex-col items-center justify-center gap-1 text-axis font-medium text-muted-foreground no-underline transition-colors duration-[120ms] hover:no-underline active:text-foreground',
              here && 'font-semibold text-foreground',
            )}
          >
            <span className="relative">
              <p.icon className="size-6" strokeWidth={here ? 2 : 1.75} />
              {dot !== undefined && (
                <Dot
                  state={dot.tone}
                  label={dot.label}
                  className="absolute -top-0.5 -right-1 shadow-[0_0_0_2px_var(--background)]"
                />
              )}
            </span>
            {p.label}
          </Link>
        )
      })}
    </nav>
  )
}

function usePast(px: number): boolean {
  const [past, setPast] = useState(false)
  useEffect(() => {
    const look = () => setPast(window.scrollY > px)
    look()
    window.addEventListener('scroll', look, { passive: true })
    return () => window.removeEventListener('scroll', look)
  }, [px])
  return past
}
