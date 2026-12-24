import { Link, type NavigateOptions } from '@tanstack/react-router'
import { ChevronRightIcon } from 'lucide-react'
import type { ReactNode } from 'react'
import { Spark } from '../viz'

/** The parts of a thing's first page, one under another: the name of each at the left, its rows beside it. */
export function Details({ children }: { children: ReactNode }) {
  return <div className="flex flex-col">{children}</div>
}

/** One part. `to` is the page that says all of it. */
export function Detail({
  title,
  to,
  all,
  place,
  children,
}: {
  title: string
  to?: NavigateOptions
  /** What `to` is called: "Every build". */
  all?: string
  place?: string
  children: ReactNode
}) {
  return (
    <section
      data-place={place}
      className="grid grid-cols-[200px_minmax(0,1fr)] gap-y-2 border-border border-t py-4 first:border-t-0 first:pt-0 last:pb-0 max-rail:grid-cols-1"
    >
      <header className="pt-2.5 max-rail:flex max-rail:items-baseline max-rail:justify-between">
        <h2 className="m-0 font-bold text-body">{title}</h2>
        {to !== undefined && (
          <Link
            {...to}
            activeProps={{}}
            className="relative mt-1 inline-flex items-center gap-1 text-muted-foreground text-ui no-underline before:absolute before:-inset-x-2 before:-inset-y-2.5 hover:text-foreground hover:no-underline"
          >
            {all}
            <ChevronRightIcon className="size-3.5" />
          </Link>
        )}
      </header>
      <div className="@container/board min-w-0">{children}</div>
    </section>
  )
}

export const DETAIL_ROW =
  'flex min-h-11 min-w-0 items-center justify-between gap-5 border-border border-t py-2 text-body first:border-t-0'

/** A name and its value. */
export function DetailRow({
  k,
  title,
  children,
}: {
  k: ReactNode
  title?: string
  children: ReactNode
}) {
  return (
    <div className={DETAIL_ROW} title={title}>
      <span className="flex-none">{k}</span>
      <span className="min-w-0 text-balance text-right text-muted-foreground tabular-nums [overflow-wrap:anywhere]">
        {children}
      </span>
    </div>
  )
}

/** A figure and how it went this day. The lines of a list start and end at the same place. */
export function Reading({
  line,
  wide = false,
  children,
}: {
  line: number[]
  /** Its list says how much of how much. */
  wide?: boolean
  children: ReactNode
}) {
  return (
    <span className="flex items-center justify-end gap-3 [&>svg]:w-30 @max-[24rem]/board:[&>svg]:w-20 [&>svg]:flex-none [&>svg]:self-center">
      <Spark values={line} tone="muted" width={120} height={20} />
      <span className={wide ? 'min-w-[8.5rem]' : 'min-w-[4rem]'}>{children}</span>
    </span>
  )
}
