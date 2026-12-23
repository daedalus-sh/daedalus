import { createContext, type ReactNode, useContext } from 'react'
import { createPortal } from 'react-dom'

/**
 * Which part of a service's page is drawn. A module draws all it knows in one view; its page shows it
 * in several: its content, its versions, its health, its lines. Outside a service's page (`all`) a view is
 * drawn whole.
 */
export type Part = 'all' | 'own' | 'changed' | 'health' | 'logs'

const Shown = createContext<Part>('all')

export const PartOf = Shown.Provider
export const usePart = (): Part => useContext(Shown)
export const useIn = (part: Part): boolean => {
  const shown = useContext(Shown)
  return shown === 'all' || shown === part
}

/** Something that belongs to one part, drawn whole inside it. */
export function In({ part, children }: { part: Part; children: ReactNode }) {
  return useIn(part) ? <PartOf value="all">{children}</PartOf> : null
}

/** Where a module's own buttons and states go on its first page: beside the hero's. */
const Slot = createContext<{ at: HTMLElement | null; opens: boolean }>({ at: null, opens: false })
export const HeroSlot = Slot.Provider
/** In the hero: whether it already has the way to open the service. Null outside one. */
export const useOpens = (): boolean | null => {
  const { at, opens } = useContext(Slot)
  return at === null ? null : opens
}

export function InHero({ children }: { children: ReactNode }) {
  const { at } = useContext(Slot)
  return at === null ? null : createPortal(<PartOf value="all">{children}</PartOf>, at)
}
