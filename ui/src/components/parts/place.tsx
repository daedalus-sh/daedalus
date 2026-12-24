import type { ReactNode } from 'react'
import { PlaceHead } from '../place-head'
import { Together } from '../together'
import { ActionSlot, PartsBlock, PartsPage, STATE, StateSlot } from './host'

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
        {state !== undefined && <span className={STATE}>{state}</span>}
        <StateSlot />
      </PlaceHead>
      <Together>
        {children}
        <PartsBlock />
      </Together>
    </PartsPage>
  )
}
