import type { ReactNode } from 'react'
import { cn } from '../lib/cn'
import { Section } from './viz'

/** A section whose content is a table, across all of the page's columns unless told less. */
export function TableSection({
  title,
  note,
  aside,
  place,
  children,
  className,
}: {
  title: ReactNode
  /** One line under the title that is always shown: a fact, not prose. */
  note?: ReactNode
  aside?: ReactNode
  place?: string
  children: ReactNode
  className?: string
}) {
  return (
    <Section
      title={title}
      note={note}
      aside={aside}
      place={place}
      className={cn('col-span-12', className)}
    >
      {children}
    </Section>
  )
}
