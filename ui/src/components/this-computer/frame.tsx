import { type ReactNode, useEffect, useLayoutEffect, useRef } from 'react'
import { cn } from '../../lib/cn'
import { useResolvedScheme } from '../../lib/scheme'
import { DEFAULT_THEME, presetById, type Scheme, themeCss } from '../../lib/theme'
import type { Box } from './use-computer'

// What an app's own page is, on a computer and on a phone: a page outside the
// router, whose pages all begin by asking the box.

export const THIS_COMPUTER = '/this-computer'

/** Where to go once the box answers: a path of this app, never an address. */
function backTo(search: string): string | null {
  const back = new URLSearchParams(search).get('back')
  return back?.startsWith('/') === true && !back.startsWith('//') ? back : null
}

/** Back to the box's screens by itself. `outside`: this app is not let in yet. */
export function useWayBack(box: Box, outside: boolean) {
  const back = useRef(backTo(window.location.search))
  // An app let in from here goes straight to the box's screens.
  if (outside) back.current ??= '/'
  useEffect(() => {
    if (box === 'here' && !outside && back.current !== null) window.location.replace(back.current)
  }, [box, outside])
}

export function Frame({
  scheme,
  className,
  children,
}: {
  scheme: Scheme
  className?: string
  children: ReactNode
}) {
  const resolved = useResolvedScheme(scheme)
  useLayoutEffect(() => {
    document.documentElement.dataset.theme = resolved
  }, [resolved])
  return (
    <>
      <style>{themeCss(presetById(DEFAULT_THEME.presetId))}</style>
      <main className={cn('mx-auto min-h-dvh max-w-[76rem] px-8 py-8 max-[40rem]:px-4', className)}>
        {children}
      </main>
    </>
  )
}

export function OutOfReach() {
  return (
    <p className="mb-6 rounded-xl border border-hairline bg-surface px-4 py-3 text-[0.84rem] text-muted-foreground">
      The box is out of reach. This page works without it, and Daedalus comes back by itself when
      the box answers.
    </p>
  )
}
