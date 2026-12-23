import { ArrowDownIcon } from 'lucide-react'
import type { ComponentProps, ReactNode } from 'react'
import { cn } from '../lib/cn'

/**
 * The title block: what this page is, how it is in one line, and what can be
 * done to it, right of the first line. `sub` is a page inside a thing (its
 * Logs, its Health), one step smaller.
 */
export function PageHead({
  title,
  aside,
  sub = false,
  place = false,
  everything = false,
  children,
}: {
  title: ReactNode
  /** The actions: one main button at most. */
  aside?: ReactNode
  sub?: boolean
  /** A place's first page: on a phone Search and the person stand beside its title. */
  place?: boolean
  /** The page ends in its Parts and logs (`id="everything"`): a way down to it. */
  everything?: boolean
  /** The line under the title. */
  children?: ReactNode
}) {
  return (
    <header
      className={cn(
        'mb-11 grid grid-cols-[minmax(0,1fr)_auto] items-start gap-x-3 [&:has(+[data-tabs])]:mb-5 max-rail:[&:has(+[data-tabs])]:mb-3.5',
        place && 'max-rail:pr-[100px]',
      )}
    >
      <h1
        data-page-title
        className={cn(
          'm-0 -ml-[0.05em] min-w-0 text-foreground [overflow-wrap:anywhere]',
          sub ? 'text-sub' : 'text-title',
        )}
      >
        {title}
      </h1>
      {aside !== undefined && (
        <div
          className={cn(
            'flex flex-none items-center gap-2',
            sub ? 'pt-0.5' : 'pt-2 max-rail:pt-0.5',
          )}
        >
          {aside}
        </div>
      )}
      {(children !== undefined || everything) && (
        <div className="col-span-full mt-2 flex min-w-0 max-w-[44rem] flex-wrap items-center gap-x-2 text-state text-muted-foreground">
          {children}
          {everything && (
            <a
              href="#everything"
              className="inline-flex items-center gap-1 font-medium text-muted-foreground hover:text-foreground hover:no-underline"
            >
              Parts and logs
              <ArrowDownIcon className="size-3.5" />
            </a>
          )}
        </div>
      )}
    </header>
  )
}

/**
 * One column for a page of forms, so a value is not a window away from its
 * name. The page's own column is the measure on every other page.
 */
export function Measure({ className, ...props }: ComponentProps<'div'>) {
  return <div className={cn('w-full', className)} {...props} />
}

/**
 * The way up, over the title: `‹ Apps › lintel`, each a link. Only what is above this page. A phone
 * has it in the title bar.
 */
export function Crumbs({ children }: { children: ReactNode }) {
  return (
    <nav
      aria-label="Above this page"
      className="absolute -top-[38px] -left-2.5 flex items-center gap-0.5 text-ui text-muted-foreground max-rail:hidden [&>a+a]:before:mr-1.5 [&>a+a]:before:text-faint [&>a+a]:before:content-['›'] [&>a:first-child]:before:mr-1 [&>a:first-child]:before:content-['‹'] [&>a]:flex [&>a]:h-[26px] [&>a]:items-center [&>a]:rounded-md [&>a]:px-1.5 [&>a]:text-muted-foreground [&>a]:no-underline [&>a:hover]:bg-raised [&>a:hover]:text-foreground"
    >
      {children}
    </nav>
  )
}
