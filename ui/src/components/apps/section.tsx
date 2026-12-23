import type { ReactNode } from 'react'
import { Section } from '../viz'

/** A section of an app's page that is not on a grid: the page's own title and space, one under another. */
export function TabSection({
  title,
  note,
  aside,
  first = false,
  children,
}: {
  title: ReactNode
  note?: ReactNode
  aside?: ReactNode
  /** The first section sits on the head's own space. */
  first?: boolean
  children: ReactNode
}) {
  return (
    <Section title={title} note={note} aside={aside ?? undefined} className={first ? '' : 'mt-11'}>
      <div>{children}</div>
    </Section>
  )
}

/** Prose that opens a section and folds behind its ⓘ. */
export const SECTION_EXPLAIN = 'explain mt-0 mb-4 max-w-[72ch] text-note text-muted-foreground'
