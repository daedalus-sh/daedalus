import type { ReactNode } from 'react'
import { useCallback, useEffect, useState } from 'react'
import { type Session, session } from '../../lib/browser-sign-in'
import { client } from '../../lib/client'
import { cn } from '../../lib/cn'
import { ERROR_NOTE } from '../settings/shared'
import { Button } from '../ui/button'
import { Skeleton } from '../ui/skeleton'

// The pages outside the frame: signing in, the first owner, the way back in. One question in the
// middle of a quiet page.

export function Gate({
  wide = false,
  title,
  lede,
  place,
  children,
}: {
  /** Room for rows with a button at their end. */
  wide?: boolean
  title: string
  lede?: ReactNode
  place?: string
  children?: ReactNode
}) {
  return (
    <main
      data-place={place}
      className={cn(
        'grid min-h-dvh content-center justify-center bg-background px-5 py-16 text-center text-foreground',
        wide ? 'grid-cols-[minmax(0,36rem)]' : 'grid-cols-[minmax(0,22rem)]',
      )}
    >
      <img src="/icon.svg" alt="" width={72} height={72} className="mx-auto size-18" />
      <h1 className="m-0 mt-6 text-sub">{title}</h1>
      {lede !== undefined && (
        <p className="m-0 mt-1.5 text-balance text-state text-muted-foreground [overflow-wrap:anywhere]">
          {lede}
        </p>
      )}
      <div className="mt-8 flex flex-col gap-4">{children}</div>
    </main>
  )
}

/** The other ways, under the button: quiet links. */
export function GateLinks({ children }: { children: ReactNode }) {
  return (
    <p className="m-0 mt-2 flex flex-wrap justify-center gap-x-5 gap-y-1 text-ui text-muted-foreground [&_a]:py-2 [&_a]:text-muted-foreground [&_a]:underline [&_a]:decoration-faint [&_a]:underline-offset-[3px] [&_a:hover]:text-foreground">
      {children}
    </p>
  )
}

/** Another way to do the same, under the button. */
export const OtherWay = ({ onClick, children }: { onClick: () => void; children: string }) => (
  <button
    type="button"
    onClick={onClick}
    className="mx-auto cursor-pointer border-0 bg-transparent py-2 text-ui text-muted-foreground underline decoration-faint underline-offset-[3px] hover:text-foreground"
  >
    {children}
  </button>
)

/** Why the last press did not work. */
export function GateError({ children }: { children: string | null }) {
  if (children === null) return null
  return (
    <p role="alert" className={ERROR_NOTE}>
      {children}
    </p>
  )
}

/**
 * This browser's session as the controller tells it, read once the page is in the browser, and again
 * on `reload`. `undefined` until the first answer.
 */
export function useSession(ask = true): [Session | undefined, () => void] {
  const [value, setValue] = useState<Session>()
  const load = useCallback(() => {
    if (!ask) return
    session()
      .then(setValue)
      .catch(() => setValue({ state: 'off' }))
  }, [ask])
  useEffect(load, [load])
  return [value, load]
}

/** What a page draws before the controller has answered. */
export function Waiting() {
  return (
    <>
      <Skeleton className="h-9 w-full rounded-lg max-rail:h-11" />
      <Skeleton className="h-9 w-full rounded-lg max-rail:h-11" />
      <Skeleton className="h-11 w-full rounded-full" />
    </>
  )
}

/** The door is not switched on for this controller, or cannot answer now. */
export function Off({ reason }: { reason?: string }) {
  if (reason !== undefined) return <GateError>{reason}</GateError>
  return (
    <p className="m-0 text-body text-muted-foreground">
      Signing in is not switched on for this Daedalus, and there is no other way in. Turn it on from
      your home, over SSH.
    </p>
  )
}

/** A label above its field, for the forms that hold something else than a plain field. */
export const FIELD = 'flex flex-col gap-1.5'

/** A command to run on the server. */
export function Shell({ children }: { children: string }) {
  return (
    <code className="block select-all rounded-lg bg-raised px-3 py-2.5 text-left font-mono text-note text-foreground [overflow-wrap:anywhere]">
      {children}
    </code>
  )
}

/** The address this page was opened at, which only the browser knows. */
export function useHost(): string {
  const [host, setHost] = useState('')
  useEffect(() => setHost(client.host()), [])
  return host
}

/** The way in, on a page that needs a signed-in browser. */
export const SignIn = () => (
  <Button asChild variant="outline">
    <a href="/access/sign-in">Sign in</a>
  </Button>
)
