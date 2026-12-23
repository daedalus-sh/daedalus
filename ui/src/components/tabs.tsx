import { Link, type LinkProps } from '@tanstack/react-router'
import { type ReactNode, useCallback, useEffect, useRef, useState } from 'react'
import { cn } from '../lib/cn'

// The row of pages inside one item. Navigation is always `replace`: stepping through tabs does not
// fill the history with every one visited on the way.

type TabItem<Id extends string = string> = {
  id: Id
  label: ReactNode
  /** Its state dot, before the label. */
  extra?: ReactNode
  /** Drawn dimmer: it is offered, but its subject is switched off. */
  muted?: boolean
}

/** A pill of the row, and its chosen look. The pages of one item and a list's groups share it. */
export const TAB =
  'inline-flex h-8 flex-none cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full px-[13px] text-ui font-medium text-muted-foreground no-underline transition-colors duration-[120ms] hover:text-foreground hover:no-underline max-rail:h-9 relative after:absolute after:inset-x-0 after:-inset-y-1.5 after:hidden max-rail:after:block'
export const TAB_ON = 'bg-selected font-semibold text-foreground'

export function TabBar<Id extends string>({
  tabs,
  active,
  linkTo,
  trailing,
}: {
  tabs: readonly TabItem<Id>[]
  active: string
  /** Where each tab goes: every caller keeps its own typed route, params and search. */
  linkTo: (id: Id) => LinkProps
  /** A control at the row's far end. */
  trailing?: ReactNode
}) {
  // A row wider than the page scrolls: the edge that has more fades, and the open tab is brought to
  // the middle.
  const nav = useRef<HTMLElement>(null)
  const [more, setMore] = useState(false)
  const [before, setBefore] = useState(false)
  const measure = useCallback(() => {
    const el = nav.current
    if (el === null) return
    setMore(el.scrollLeft + el.clientWidth < el.scrollWidth - 4)
    setBefore(el.scrollLeft > 4)
  }, [])
  useEffect(() => {
    const el = nav.current
    if (el === null) return
    const tab = el.querySelector<HTMLElement>(`[data-tab="${active}"]`)
    if (tab !== null) el.scrollLeft = tab.offsetLeft - (el.clientWidth - tab.offsetWidth) / 2
    measure()
    const ro = new ResizeObserver(measure)
    ro.observe(el)
    return () => ro.disconnect()
  }, [measure, active])
  return (
    <div data-tabs="" className="mb-7 flex items-center gap-3 max-rail:mb-5">
      <nav
        ref={nav}
        onScroll={measure}
        className={cn(
          // The first word stands on the title's left edge, so its pill starts 13px before it. On a
          // phone the row runs to the window's edges and starts at the page's padding.
          'relative -ml-[13px] flex min-w-0 gap-0.5 overflow-x-auto [scrollbar-width:none] [&::-webkit-scrollbar]:hidden',
          'max-rail:-mx-5 max-rail:flex-1 max-rail:px-5 max-rail:py-1.5 max-rail:-my-1.5',
          more &&
            !before &&
            '[mask-image:linear-gradient(to_right,black_calc(100%-2.5rem),transparent)]',
          !more &&
            before &&
            '[mask-image:linear-gradient(to_left,black_calc(100%-2.5rem),transparent)]',
          more &&
            before &&
            '[mask-image:linear-gradient(to_right,transparent,black_2.5rem,black_calc(100%-2.5rem),transparent)]',
        )}
      >
        {tabs.map((t) => (
          <Link
            key={t.id}
            {...linkTo(t.id)}
            data-tab={t.id}
            className={cn(TAB, t.id === active && TAB_ON, t.muted === true && 'text-faint')}
            aria-current={t.id === active ? 'page' : undefined}
            // `active` is the only source of which tab is on: Link's own match would keep a default
            // tab lit beside the chosen one.
            activeProps={{}}
            replace
          >
            {t.extra}
            {t.label}
          </Link>
        ))}
      </nav>
      {trailing !== undefined && <span className="ml-auto flex-none">{trailing}</span>}
    </div>
  )
}
