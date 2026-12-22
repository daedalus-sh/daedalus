import type { ReactNode } from 'react'
import { useCallback, useEffect, useState } from 'react'
import { type Session, session } from '../../lib/browser-sign-in'
import { cn } from '../../lib/cn'
import { ERROR_NOTE, NOTE_SHOWN } from '../settings/shared'
import { Card, CardContent, CardHeader } from '../ui/card'
import { Skeleton } from '../ui/skeleton'

// The frame of the controller's own sign-in pages (routes/access*.tsx): the
// card /login draws, centred on the bare canvas (routes/__root.tsx gives
// these pages no shell: a person signed in here alone has no session the
// shell's reads would accept).

/** A label above its field. */
export const FIELD = 'flex flex-col gap-1.5'

export function AccessCard({
  title,
  lede,
  wide = false,
  children,
}: {
  title: string
  lede?: ReactNode
  wide?: boolean
  children: ReactNode
}) {
  return (
    <div className="flex min-h-dvh items-center justify-center px-4 py-10">
      <Card className={cn('w-full max-w-[24rem] gap-6 py-7', wide && 'max-w-[40rem]')}>
        <CardHeader className="justify-items-center gap-3 text-center">
          <img
            src="/icon.svg"
            alt=""
            width={44}
            height={44}
            className="size-11 rounded-[11px] shadow-[inset_0_1px_0_var(--hairline-hi)]"
          />
          <div className="flex flex-col gap-1.5">
            <h1 className="m-0 text-[1.25rem] leading-tight tracking-[-0.02em] [font-weight:620]">
              {title}
            </h1>
            {lede !== undefined && (
              <p className="m-0 text-[0.82rem] text-muted-foreground leading-relaxed">{lede}</p>
            )}
          </div>
        </CardHeader>
        <CardContent className="flex flex-col gap-5">{children}</CardContent>
      </Card>
    </div>
  )
}

/**
 * This browser's session as the controller tells it, read once the page is
 * in the browser (the server never holds the cookie), and again on `reload`.
 * `undefined` until the first answer.
 */
export function useSession(): [Session | undefined, () => void] {
  const [value, setValue] = useState<Session>()
  const load = useCallback(() => {
    session()
      .then(setValue)
      .catch(() => setValue({ state: 'off' }))
  }, [])
  useEffect(load, [load])
  return [value, load]
}

/** What a page draws before the controller has answered. */
export function Waiting() {
  return (
    <div className="flex flex-col gap-3">
      <Skeleton className="h-9 w-full" />
      <Skeleton className="h-9 w-full" />
    </div>
  )
}

/** The door is not switched on for this controller, or cannot answer now. */
export function Off({ reason }: { reason?: string }) {
  if (reason !== undefined) return <p className={ERROR_NOTE}>{reason}</p>
  return (
    <p className={NOTE_SHOWN}>
      This controller's own sign-in is not switched on, and it is the only one this control panel
      has. Turn it on from the box over SSH.
    </p>
  )
}
