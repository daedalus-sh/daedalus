import { type ReactNode, useEffect, useLayoutEffect, useRef } from 'react'
import { cn } from '../../lib/cn'
import { useResolvedScheme } from '../../lib/scheme'
import { DEFAULT_THEME, presetById, type Scheme, themeCss } from '../../lib/theme'
import type { Box } from './use-computer'

// What an app's own page is, on a computer and on a phone: a page outside the
// router, whose pages all begin by asking the box.

export const THIS_COMPUTER = '/this-computer'

/** An app let in from here goes on to the server's pages. `outside`: it is not let in yet. */
export function useWayIn(box: Box, outside: boolean) {
  const was = useRef(outside)
  if (outside) was.current = true
  useEffect(() => {
    if (box === 'here' && !outside && was.current) window.location.replace('/')
  }, [box, outside])
}

/** Daedalus's own colours, for a page drawn before anyone said which theme is theirs. */
export function OwnTheme({ scheme }: { scheme: Scheme }) {
  const resolved = useResolvedScheme(scheme)
  useLayoutEffect(() => {
    document.documentElement.dataset.theme = resolved
  }, [resolved])
  return <style>{themeCss(presetById(DEFAULT_THEME.presetId))}</style>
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
  return (
    <>
      <OwnTheme scheme={scheme} />
      <main className={cn('mx-auto min-h-dvh max-w-[76rem] px-8 py-8 max-[40rem]:px-4', className)}>
        {children}
      </main>
    </>
  )
}

export function OutOfReach() {
  return (
    <p className="mb-6 rounded-xl border border-hairline bg-surface px-4 py-3 text-[0.84rem] text-muted-foreground">
      The server is out of reach. This page works without it.
    </p>
  )
}
