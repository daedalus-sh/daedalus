import { createContext, type ReactNode, useCallback, useContext, useMemo, useState } from 'react'
import { createPortal } from 'react-dom'
import { cn } from '../../lib/cn'
import { Section } from '../viz'

// The last block of a page, "Parts and logs". A page's boards say what they are made of where they
// say it (a service's head, its release notes, its log), and on a page that has this block each of
// those becomes one row of it. The page's state line and its one way out go to the head the same way.

/** In the order they stand in. */
const GROUPS = ['logs', 'changed', 'service', 'beside', 'more'] as const
export type PartGroup = (typeof GROUPS)[number]
type Slot = PartGroup | 'state' | 'action'

type Slots = {
  at: Partial<Record<Slot, HTMLElement>>
  put: (s: Slot, el: HTMLElement | null) => void
}
const Parts = createContext<Slots | null>(null)

/** Whether this is a page whose parts fold into its last block. */
export const useFolds = (): boolean => useContext(Parts) !== null

/** `on` false is a page without the block: what is inside draws itself in place. */
export function PartsPage({ on = true, children }: { on?: boolean; children: ReactNode }) {
  const [at, setAt] = useState<Slots['at']>({})
  // Always the same function: a slot whose ref changed would leave and come back for ever.
  const put = useCallback<Slots['put']>(
    (s, el) =>
      setAt((was) => (was[s] === (el ?? undefined) ? was : { ...was, [s]: el ?? undefined })),
    [],
  )
  const slots = useMemo<Slots>(() => ({ at, put }), [at, put])
  return on ? <Parts.Provider value={slots}>{children}</Parts.Provider> : children
}

function useSlot(slot: Slot) {
  const put = useContext(Parts)?.put
  return useMemo(() => (el: HTMLElement | null) => put?.(slot, el), [put, slot])
}

/** One part of the state line: a dot stands after it only when it says something and more follows. */
export const STATE =
  "inline-flex min-w-0 flex-wrap items-center gap-x-2 text-balance empty:hidden after:text-faint [:root:has(#everything_li)_&:not(:empty)]:after:content-['·'] max-rail:mr-1 max-rail:after:hidden!"

/** Where the state line lands: a child of the page's head. */
export function StateSlot() {
  return <span ref={useSlot('state')} className={STATE} />
}
/** Where the page's way out lands, right of its title. One: the first of them. */
export function ActionSlot() {
  return <span ref={useSlot('action')} className="contents [&>*:not(:first-child)]:hidden" />
}

/** The block itself; nothing while it has no rows. */
export function PartsBlock() {
  return (
    <Section
      id="everything"
      title="Parts and logs"
      place="parts"
      className="mt-11 [&:not(:has(li))]:hidden"
    >
      <div className="[clip-path:inset(1px_-12px_0_-12px)]">
        {GROUPS.map((g) => (
          <Group key={g} of={g} />
        ))}
      </div>
    </Section>
  )
}
function Group({ of }: { of: PartGroup }) {
  return (
    <ul ref={useSlot(of)} className={cn('m-0 list-none p-0', '[&>li]:border-t!')} aria-label={of} />
  )
}

function Into({ slot, children }: { slot: Slot; children: ReactNode }) {
  const el = useContext(Parts)?.at[slot]
  return el === undefined ? null : createPortal(children, el)
}
/** Rows for the last block. */
export const PartRows = ({ of, children }: { of: PartGroup; children: ReactNode }) => (
  <Into slot={of}>{children}</Into>
)
/** How the page's subject is, in the head. */
export const PageState = ({ children }: { children: ReactNode }) => (
  <Into slot="state">{children}</Into>
)
/** Before it is known: a grey bar as high as the line, so the tabs under it stay where they are. */
export const PageStateSoon = () => (
  <PageState>
    <span className="inline-flex h-[1lh] items-center">
      <span
        role="img"
        aria-label="Not read yet"
        className="h-2.5 w-[180px] rounded-full bg-raised"
      />
    </span>
  </PageState>
)
export const PageAction = ({ children }: { children: ReactNode }) => (
  <Into slot="action">{children}</Into>
)
