import type { ReactNode } from 'react'
import { PlaceHead } from '../place-head'
import { ActionSlot, PartsBlock, PartsPage, StateSlot } from './host'

/** A page of the Server place: its head, what it shows, and last what it is made of. */
export function ServerPage({
  page,
  sub,
  aside,
  state,
  children,
}: {
  /** Its key on the map (lib/places.ts). */
  page: string
  sub?: string
  aside?: ReactNode
  /** The line under the title, when the page itself knows it before its parts do. */
  state?: ReactNode
  children: ReactNode
}) {
  return (
    // Another page's parts are not this one's: the slots start empty.
    <PartsPage key={page}>
      <PlaceHead
        page={page}
        {...(sub === undefined ? {} : { sub })}
        everything
        aside={
          <>
            {aside}
            <ActionSlot />
          </>
        }
      >
        {state !== undefined && (
          <span className="inline-flex min-w-0 flex-wrap items-center gap-x-2 max-rail:mr-1 after:text-faint after:content-['·'] max-rail:after:hidden!">
            {state}
          </span>
        )}
        <StateSlot />
      </PlaceHead>
      {children}
      <PartsBlock />
    </PartsPage>
  )
}
