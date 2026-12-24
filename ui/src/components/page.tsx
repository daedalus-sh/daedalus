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
  mark,
  sub = false,
  place = false,
  everything = false,
  children,
}: {
  title: ReactNode
  /** The actions: one main button at most. */
  aside?: ReactNode
  /** A picture at the right of the whole head, beside the line too. */
  mark?: ReactNode
  sub?: boolean
  /** A place's first page: on a phone Search and the person stand beside its title. */
  place?: boolean
  /** The page ends in its Parts and logs (`id="everything"`): a way down to it, but on a phone. */
  everything?: boolean
  /** The line under the title. */
  children?: ReactNode
}) {
  // A long title takes a phone's whole width: its actions stand under the line.
  const long = typeof title === 'string' && title.length > 22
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
          long && 'text-balance max-rail:col-span-full',
        )}
      >
        {title}
      </h1>
      {aside !== undefined && (
        <div
          className={cn(
            'flex flex-none items-center gap-2',
            sub ? 'pt-0.5' : 'pt-2 max-rail:pt-0.5',
            long && 'max-rail:order-last max-rail:col-span-full max-rail:pt-4',
          )}
        >
          {aside}
        </div>
      )}
      {mark !== undefined && <div className="row-span-2 pt-0.5 max-rail:row-span-1">{mark}</div>}
      {(children !== undefined || everything) && (
        <div
          className={cn(
            mark === undefined ? 'col-span-full' : 'col-start-1 max-rail:col-span-full',
            place && 'max-rail:-mr-[100px]',
            // Its line is there before its words are.
            everything && 'min-h-[1lh]',
            'mt-2 flex min-w-0 max-w-[44rem] flex-wrap items-center gap-x-2 text-pretty text-state text-muted-foreground',
            // A state in two lines has its dot at the first.
            '[&_span>span:empty:first-child]:mt-[calc((1lh-0.5rem)/2)] [&_span>span:empty:first-child]:self-start',
          )}
        >
          {children}
          {everything && (
            <a
              href="#everything"
              className="relative inline-flex items-center gap-1 font-medium before:absolute before:-inset-x-2 before:-inset-y-2.5 text-muted-foreground hover:text-foreground hover:no-underline [:root:not(:has(#everything_li))_&]:hidden max-rail:hidden"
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
      className="absolute -top-[38px] -left-2.5 flex items-center gap-0.5 text-ui text-muted-foreground max-rail:hidden [&>a]:flex [&>a]:h-[26px] [&>a]:items-center [&>a]:gap-1 [&>a]:rounded-md [&>a]:px-1.5 [&_svg]:size-4 [&_svg]:flex-none [&>a]:text-muted-foreground [&>a]:no-underline [&>a:hover]:bg-raised [&>a:hover]:text-foreground"
    >
      {children}
    </nav>
  )
}
