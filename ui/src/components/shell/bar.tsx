import { Link } from '@tanstack/react-router'
import { Laptop, PanelLeft, Search, Server, Settings } from 'lucide-react'
import {
  type CSSProperties,
  type ReactNode,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from 'react'
import type { Account } from '../../core/settings/types'
import { client } from '../../lib/client'
import { hasOwnPage, thisDevice } from '../../lib/client/device'
import { SEARCH_KEY } from '../../lib/client/keys'
import { cn } from '../../lib/cn'
import type { PlaceDots } from '../../lib/home'
import type { ModuleManifest } from '../../lib/modules/manifest'
import { PLACES } from '../../lib/places'
import type { ThemeChoice } from '../../lib/theme'
import { AccountMenu } from '../account-menu'
import { AppIcon } from '../controls'
import { IconTile } from '../icon-tile'
import { useDown } from '../tab-status'
import { THIS_COMPUTER } from '../this-computer/frame'
import { useOwn } from '../this-computer/own'
import { Dot } from '../viz'
import { DEVICE_ICON, deviceTo, type Open, type Row, rootOf } from './open'
import { BarTip, useBarTip } from './tip'

// The left bar. The four places never move; what the page is inside of stands under them, with its
// items. Folded, it is a column of the same icons and each says its name under the pointer.

/** One line of the bar. */
export const NAV = cn(
  'relative mb-px flex h-8 w-full flex-none cursor-pointer items-center gap-2.5 rounded-md border-0 bg-transparent px-2.5 text-left',
  'select-none text-ui font-medium text-muted-foreground no-underline outline-offset-[-2px] transition-colors duration-[120ms] hover:no-underline',
  'hover:bg-bar-hover hover:text-foreground active:bg-press',
  '[&>svg]:size-4 [&>svg]:flex-none',
  'nav-collapsed:h-9 nav-collapsed:w-10 nav-collapsed:justify-center nav-collapsed:px-0 nav-collapsed:[&>svg]:size-[18px]',
)
/** The open line. What fills it is `Fill`, which slides from the one before. */
const NAV_ON = 'font-semibold text-foreground hover:bg-transparent active:bg-transparent'
const LABEL = 'min-w-0 flex-1 truncate nav-collapsed:hidden'
/** Over the icon's corner when folded, ringed by the frame. */
const DOT =
  'nav-collapsed:absolute nav-collapsed:top-[5px] nav-collapsed:right-1 nav-collapsed:shadow-[0_0_0_2px_var(--sidebar)]'

export function Bar({
  open,
  modules,
  dots,
  account,
  theme,
  peek,
  alone,
  onFold,
  onClose,
  onSearch,
}: {
  open: Open
  modules: readonly ModuleManifest[]
  dots: PlaceDots
  account: Promise<Account | null>
  theme: ThemeChoice
  peek: boolean
  /** Nothing of the server's can be opened. */
  alone: boolean
  onFold: () => void
  onClose: () => void
  onSearch: () => void
}) {
  const bar = useRef<HTMLElement>(null)
  const tip = useBarTip(peek)
  useEffect(() => {
    if (!peek) return
    const out = (e: PointerEvent) => {
      if (e.target instanceof Node && bar.current?.contains(e.target) !== true) onClose()
    }
    document.addEventListener('pointerdown', out)
    return () => document.removeEventListener('pointerdown', out)
  }, [peek, onClose])
  const inside = open.thing
  const place = inside === null && !open.lost ? PLACES.indexOf(open.place) : -1
  return (
    <nav
      ref={bar}
      aria-label="Main"
      data-place="frame/bar"
      {...tip.on}
      className={cn(
        'fixed inset-y-0 left-0 z-20 flex w-(--sidebar-w) flex-col max-rail:hidden',
        'pt-[calc(12px+var(--inset-top))] pr-2.5 pb-[calc(10px+env(safe-area-inset-bottom))] pl-[calc(10px+env(safe-area-inset-left))]',
        'nav-collapsed:pr-4 nav-collapsed:pl-[calc(16px+env(safe-area-inset-left))]',
        'lights:nav-collapsed:px-[22px]',
        peek &&
          'slide-in-from-left-2 fade-in z-40 w-[calc(var(--bar)+env(safe-area-inset-left))] animate-in duration-150 rounded-r-2xl bg-sidebar shadow-float',
      )}
    >
      <div className="mb-2.5 flex h-8 flex-none items-center pl-2.5 nav-collapsed:mb-1.5 nav-collapsed:h-auto nav-collapsed:flex-col nav-collapsed:gap-3 nav-collapsed:p-0 nav-collapsed:pt-2.5 lights:pl-[76px] lights:nav-collapsed:pt-9 lights:nav-collapsed:pl-0">
        <Link
          to={alone ? THIS_COMPUTER : '/'}
          className="flex min-w-0 flex-1 items-center gap-[9px] text-ui font-bold text-foreground no-underline hover:no-underline"
          aria-label="Daedalus"
        >
          <img src="/icon.svg" alt="" width={22} height={22} className="flex-none rounded-[6px]" />
          <span className="truncate nav-collapsed:hidden">Daedalus</span>
        </Link>
        <button
          type="button"
          className={cn(NAV, 'mb-0 size-8 justify-center px-0 nav-collapsed:h-8')}
          onClick={onFold}
          aria-label="Fold the bar"
          data-tip="Fold the bar  ["
          data-tip-always=""
        >
          <PanelLeft />
        </button>
      </div>

      {!alone && (
        <>
          <button
            type="button"
            className={NAV}
            onClick={onSearch}
            aria-label="Search"
            data-tip={`Search  ${SEARCH_KEY}`}
          >
            <Search />
            <span className={LABEL}>Search</span>
            <kbd className="font-sans text-note font-normal nav-collapsed:hidden">{SEARCH_KEY}</kbd>
          </button>
          {hasOwnPage && <OwnRow on={open.own} />}

          <div className="h-5 flex-none" />
          <div className="relative flex-none">
            <Fill at={place} />
            {PLACES.map((p) => {
              const here = p === open.place && !open.lost
              const dot = dots[p.id]
              return (
                <Link
                  key={p.id}
                  {...rootOf(p, modules).to}
                  activeProps={{}}
                  aria-current={here && inside === null ? 'page' : undefined}
                  className={cn(NAV, here && 'text-foreground', here && inside === null && NAV_ON)}
                  aria-label={p.label}
                  data-tip={dot === undefined ? p.label : `${p.label}, ${dot.label}`}
                >
                  <p.icon />
                  <span className={LABEL}>{p.label}</span>
                  {dot !== undefined && <Dot state={dot.tone} label={dot.label} className={DOT} />}
                </Link>
              )
            })}
          </div>
        </>
      )}

      {alone && <ServerRow />}

      {inside !== null && <Inside key={inside.name} inside={inside} modules={modules} />}

      {!alone && (
        <div className="mt-auto flex-none pt-2.5" data-place="frame/account#Menu">
          <AccountMenu
            account={account}
            theme={theme}
            triggerClassName={cn(NAV, 'mb-0', open.place.id === 'settings' && 'text-foreground')}
            labelClassName={LABEL}
            trailing={<Settings className="nav-collapsed:hidden" />}
          />
        </div>
      )}
      <BarTip at={tip.at} />
    </nav>
  )
}

/** The server, while this app is not signed in to it: it is there, and one press opens it. */
function ServerRow() {
  const can = useOwn()?.canSignIn === true
  return (
    <Link
      {...deviceTo(null)}
      activeProps={{}}
      aria-label="Your server, sign in"
      data-tip="Your server, sign in"
      data-place="frame/bar#Your server"
      className={cn(NAV, 'mt-2.5')}
      onClick={() => {
        // What goes wrong is said on the page this opens.
        if (can) void client.computer?.ask({ do: 'let_in', tunnel: false }).catch(() => undefined)
      }}
    >
      <Server />
      <span className={LABEL}>Your server</span>
      <span className="text-note font-semibold text-foreground nav-collapsed:hidden">Sign in</span>
    </Link>
  )
}

/** The device the app runs on, one press away wherever the page is. */
function OwnRow({ on }: { on: boolean }) {
  const own = useOwn()
  const Icon = DEVICE_ICON[own?.os ?? ''] ?? Laptop
  return (
    <Link
      {...deviceTo(null)}
      activeProps={{}}
      aria-label={thisDevice()}
      data-tip={thisDevice()}
      className={cn(NAV, on && 'text-foreground')}
    >
      <Icon />
      <span className={LABEL}>{thisDevice()}</span>
    </Link>
  )
}

function Inside({
  inside,
  modules,
}: {
  inside: NonNullable<Open['thing']>
  modules: readonly ModuleManifest[]
}) {
  const pages = useMemo(() => inside.rows.flatMap((r) => r.pages), [inside])
  const down = useDown(pages, modules)
  const [list, more] = useMore(inside)
  return (
    <div
      ref={list}
      onScroll={more.measure}
      data-place="frame/bar#Inside a thing"
      className={cn(
        'fade-in animate-in duration-150 motion-reduce:animate-none -mx-2.5 mt-[18px] flex min-h-0 flex-initial flex-col overflow-y-auto px-2.5 [scrollbar-width:none] [&::-webkit-scrollbar]:hidden',
        'nav-collapsed:-mx-1.5 nav-collapsed:mt-2.5 nav-collapsed:border-input nav-collapsed:border-t nav-collapsed:px-1.5 nav-collapsed:pt-2.5',
        more.below && '[mask-image:linear-gradient(black_calc(100%-40px),transparent)]',
      )}
    >
      <Head inside={inside} />
      <div className="relative flex-none">
        <Fill at={inside.rows.findIndex((r) => r.on)} />
        {inside.rows.map((r) => (
          <Link
            key={r.id}
            {...r.to}
            activeProps={{}}
            data-tab={tabOf(r)}
            aria-current={r.on ? 'page' : undefined}
            className={cn(NAV, r.on && NAV_ON)}
            aria-label={r.label}
            data-tip={r.label}
          >
            <r.icon />
            <span className={LABEL}>{r.label}</span>
            {down(r.pages) && (
              <Dot state="bad" label="Something here does not answer" className={DOT} />
            )}
          </Link>
        ))}
      </div>
    </div>
  )
}

/** What the rows below are of. Its first page is the first of them, so it is a title and no link. */
function Head({ inside }: { inside: NonNullable<Open['thing']> }) {
  if (inside.place)
    return (
      <div className="flex h-7 flex-none select-none items-center px-2.5 text-note font-medium text-muted-foreground nav-collapsed:hidden">
        {inside.name}
      </div>
    )
  return (
    <div
      data-tip={inside.name}
      className="mb-0.5 flex h-9 flex-none select-none items-center gap-2.5 px-2.5 text-ui font-bold nav-collapsed:w-10 nav-collapsed:justify-center nav-collapsed:px-0 [&>svg]:size-4 [&>svg]:flex-none nav-collapsed:[&>svg]:size-[18px]"
    >
      <Face face={inside.face} />
      <span className={LABEL}>{inside.name}</span>
    </div>
  )
}

/** The open line's fill: one of a group, so it slides to the next line and does not jump. */
function Fill({ at }: { at: number }) {
  if (at < 0) return null
  return (
    <span
      aria-hidden="true"
      style={{ '--at': at } as CSSProperties}
      className={cn(
        'absolute inset-x-0 top-0 h-8 translate-y-[calc(var(--at)*33px)] rounded-md bg-selected transition-transform duration-200 ease-(--glide)',
        'nav-collapsed:h-9 nav-collapsed:w-10 nav-collapsed:translate-y-[calc(var(--at)*37px)]',
      )}
    />
  )
}

/** The page a row opens, by its tab. A row of several pages leaves it to the tabs on the page. */
function tabOf(row: Row): string | undefined {
  if (row.pages.length > 1) return undefined
  return row.pages[0]?.key.split(/[:/]/).at(-1) ?? row.id
}

function Face({ face }: { face: NonNullable<Open['thing']>['face'] }): ReactNode {
  if ('app' in face)
    return (
      <span className="-mx-0.5 flex-none nav-collapsed:mx-0">
        <AppIcon name={face.app} hasIcon={face.icon} size={20} />
      </span>
    )
  if ('mark' in face)
    return (
      <span className="-mx-0.5 flex-none nav-collapsed:mx-0">
        <IconTile src={face.mark} size={20} />
      </span>
    )
  return <face.icon />
}

/** Whether there is more of the list below, and the open row in view. */
function useMore(inside: object) {
  const list = useRef<HTMLDivElement>(null)
  const [below, setBelow] = useState(false)
  const measure = useCallback(() => {
    const el = list.current
    if (el !== null) setBelow(el.scrollHeight - el.clientHeight - el.scrollTop > 4)
  }, [])
  // biome-ignore lint/correctness/useExhaustiveDependencies: another page is another open row.
  useEffect(() => {
    list.current?.querySelector('[aria-current]')?.scrollIntoView({ block: 'nearest' })
    measure()
    window.addEventListener('resize', measure)
    return () => window.removeEventListener('resize', measure)
  }, [inside, measure])
  return [list, { below, measure }] as const
}
