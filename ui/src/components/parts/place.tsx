import type { ReactNode } from 'react'
import { PlaceHead } from '../place-head'
import { ActionSlot, PartsBlock, PartsPage, StateSlot } from './host'

/** A page of the Server place: its head, what it shows, and last what it is made of. */
export function ServerPage({
  page,
  sub,
  aside,
  state,
  parts = true,
  children,
}: {
  /** Its key on the map (lib/places.ts). */
  page: string
  sub?: string
  aside?: ReactNode
  /** The line under the title, when the page itself knows it before its parts do. */
  state?: ReactNode
  /** False for a page that has no Parts and logs. */
  parts?: boolean
  children: ReactNode
}) {
  return (
    // Another page's parts are not this one's: the slots start empty.
    <PartsPage key={page}>
      <PlaceHead
        page={page}
        {...(sub === undefined ? {} : { sub })}
        everything={parts}
        aside={
          <>
            {aside}
            <ActionSlot />
          </>
        }
      >
        {state !== undefined && (
          <span className="inline-flex min-w-0 flex-wrap items-center gap-x-2 after:text-faint after:content-['·']">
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
