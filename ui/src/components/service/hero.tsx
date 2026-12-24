import type { ReactNode } from 'react'
import { Fragment, useMemo, useState } from 'react'
import { WayUp } from '../place-head'
import type { At } from '../shell/open'
import { Dot, type DotState } from '../viz'
import { HeroSlot } from './parts'

/** What is said of one thing, on one line: what is not known is left out. */
export function States({ of }: { of: readonly (string | null)[] }) {
  return of
    .filter((s) => s !== null)
    .map((s, i) => (
      <Fragment key={s}>
        {i > 0 && <span aria-hidden="true">·</span>}
        <span>{s}</span>
      </Fragment>
    ))
}

/**
 * The head of an app's or a service's own page: its picture, its name, what it is, how it is, and
 * what can be done, with a picture of what it does now at the right. `children` is the page under it:
 * a module's own buttons in it come up here.
 */
export function Hero({
  at,
  face,
  name,
  line,
  state,
  actions,
  picture,
  opens = false,
  children,
}: {
  at: At
  face: ReactNode
  name: ReactNode
  line: ReactNode
  /** How it is, and who can open it: a dot and a sentence. Null before it was read. */
  state?: { dot: DotState; says: ReactNode } | null | undefined
  actions?: ReactNode
  picture?: ReactNode
  /** `actions` already opens it: a module under it adds no second way. */
  opens?: boolean
  children?: ReactNode
}) {
  const [slot, setSlot] = useState<HTMLElement | null>(null)
  const hero = useMemo(() => ({ at: slot, opens }), [slot, opens])
  return (
    <>
      <WayUp at={at} />
      <header className="mb-11 grid grid-cols-[minmax(0,1fr)_auto] items-center gap-x-10 gap-y-7 @max-[52rem]/page:grid-cols-1">
        <div className="min-w-0">
          <div className="flex items-center gap-4.5">
            {face}
            <h1
              data-page-title
              className="m-0 min-w-0 text-foreground text-title [overflow-wrap:anywhere]"
            >
              {name}
            </h1>
          </div>
          {line !== '' && (
            <p className="mt-4 mb-0 max-w-[44rem] text-foreground text-state">{line}</p>
          )}
          {state === null && <p className="mt-2 mb-0 h-6" />}
          {state != null && (
            <p className="mt-2 mb-0 flex min-h-6 items-baseline gap-2 text-muted-foreground">
              <span className="flex-none -translate-y-px">
                <Dot state={state.dot} />
              </span>
              <span className="flex min-w-0 flex-wrap gap-x-2">{state.says}</span>
            </p>
          )}
          <div className="mt-5 flex flex-wrap items-center gap-2 has-[>span:only-child:empty]:hidden">
            {actions}
            <span ref={setSlot} className="contents" />
          </div>
        </div>
        {picture !== undefined && (
          <div className="w-[452px] @max-[72rem]/page:w-[340px] @max-[52rem]/page:w-full @max-[52rem]/page:max-w-[452px]">
            {picture}
          </div>
        )}
      </header>
      <HeroSlot value={hero}>{children}</HeroSlot>
    </>
  )
}
