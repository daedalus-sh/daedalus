// A section of a page and the fact layouts that fill one. No box around it: its title and the space
// between sections are the separation.

import type { CSSProperties, ReactNode } from 'react'
import { cn } from '../../lib/cn'
import { type Tone, toneStyle } from '../../lib/tone'
import { EXPLAIN_FOLDED, ExplainToggle } from '../explain'
import { useIn } from '../service/parts'
import { across } from './across'

/** The page's sections side by side. Twelve columns of the page's own column (`@container/page`), not
    of the window: a folded bar gives the same page more room. */
export const BOARD_GRID =
  'grid grid-cols-12 empty:hidden gap-x-6 gap-y-11 @min-[56rem]/page:gap-x-10 @max-[62rem]/page:[grid-auto-flow:dense]'

/** A section's cell in `BOARD_GRID`: its span, then half or all, then all. */
export const BOARD = cn(
  'group/board relative flex min-w-0 flex-col',
  '[grid-column:span_var(--span,12)]',
  '@max-[62rem]/page:[grid-column:span_var(--span-md,clamp(6,calc((var(--span,12)-6)*12),12))]',
  '@max-[47.5rem]/page:[grid-column:span_12]',
)

/** The title line. The reading at the right drops under a long title instead of cutting it. */
export const BOARD_HEAD = 'flex min-h-7 flex-wrap items-baseline justify-between gap-x-4 gap-y-1'

/** The content. A query container, so what is inside follows the width it got. */
export const BOARD_BODY = '@container/board flex flex-1 flex-col gap-3 pt-3.5'

/** A section's title. The skeleton uses it too, so nothing shifts on load. */
export const BOARD_TITLE = 'm-0 flex min-w-0 items-center gap-2 text-section text-foreground'

export type SectionProps = {
  title: ReactNode
  /** The section's id on the design map: the screen test finds it by this. */
  place?: string
  /** The quiet line under the title. */
  note?: ReactNode
  /** A reading or an action at the right of the title. */
  aside?: ReactNode
  id?: string
  className?: string
  style?: CSSProperties
  children?: ReactNode
}

/** One section: a title, an optional reading beside it, and content. */
export function Section({
  title,
  place,
  note,
  aside,
  id,
  className,
  style,
  children,
}: SectionProps) {
  // On a service's page a section is its own content, unless it says otherwise.
  if (!useIn('own')) return null
  return (
    <section
      id={id}
      data-place={place}
      className={cn('group/board relative flex min-w-0 scroll-mt-6 flex-col', className)}
      style={style}
    >
      <header className={BOARD_HEAD}>
        <h2 className={BOARD_TITLE}>
          <span className="min-w-0 [overflow-wrap:anywhere]">{title}</span>
          <ExplainToggle className="-my-1 hidden group-has-[.explain]/board:inline-flex" />
        </h2>
        {aside !== undefined && (
          <div className="min-w-0 text-muted-foreground text-ui tabular-nums max-rail:has-[input]:order-last max-rail:has-[input]:mt-2 max-rail:has-[input]:w-full">
            {aside}
          </div>
        )}
        {note !== undefined && (
          <div className="basis-full text-subdued text-ui">
            <div className="max-w-[44rem] text-pretty">{note}</div>
          </div>
        )}
      </header>
      <div className={cn(BOARD_BODY, EXPLAIN_FOLDED)}>{children}</div>
    </section>
  )
}

/** A section on a `BoardGrid`, with its share of the twelve columns. */
export function Board({
  title,
  aside,
  span = 6,
  spanMd,
  place,
  children,
}: {
  title: string
  aside?: ReactNode
  span?: 3 | 4 | 6 | 8 | 9 | 12
  /** On a middle-sized page a section is half or all by its `span`; 12 says it fills the row there. */
  spanMd?: 6 | 12
  place?: string
  children: ReactNode
}) {
  return (
    <Section
      title={title}
      aside={aside}
      place={place}
      className={BOARD}
      style={{
        ['--span' as string]: String(span),
        ...(spanMd === undefined ? {} : { ['--span-md' as string]: String(spanMd) }),
      }}
    >
      {children}
    </Section>
  )
}

export function BoardGrid({ children }: { children: ReactNode }) {
  return <div className={BOARD_GRID}>{children}</div>
}

/**
 * A few figures read across, inside a section. A tone is for the one figure that can be a fault; the
 * rest stay ink.
 */
export function Measures({ items }: { items: { k: string; v: ReactNode; tone?: Tone }[] }) {
  return (
    <dl className={cn('m-0 grid gap-x-6 gap-y-5', across(items.length, 'board'))}>
      {items.map((m) => (
        <div
          key={m.k}
          className="flex min-w-0 flex-col-reverse justify-end gap-0.5"
          style={m.tone === undefined ? undefined : toneStyle(m.tone)}
        >
          <dt className="text-muted-foreground text-ui">{m.k}</dt>
          <dd
            className={cn(
              'm-0 text-section tabular-nums [overflow-wrap:anywhere]',
              m.tone === undefined ? 'text-foreground' : 'text-(--tone-ink)',
            )}
          >
            {m.v}
          </dd>
        </div>
      ))}
    </dl>
  )
}

/** One fact: name left, value right. 36 high in a panel and beside other sections. */
export const FACT =
  'flex min-h-9 min-w-0 flex-wrap items-baseline justify-between gap-x-5 gap-y-0.5 border-border border-b py-2 last:border-b-0'

/**
 * Facts. As a `list`, one a row: name left, value right, for identifiers and settings. Otherwise short
 * readings in columns, name over value.
 */
export function Facts({ rows, list }: { rows: { k: string; v: ReactNode }[]; list?: boolean }) {
  if (list === true) {
    return (
      <dl className="-my-2 m-0 block">
        {rows.map((r) => (
          <div key={r.k} className={cn(FACT, 'flex-nowrap')}>
            <dt className="max-w-[62%] flex-none text-muted-foreground text-ui">{r.k}</dt>
            <dd className="m-0 ml-auto min-w-0 text-balance text-right text-ui tabular-nums [overflow-wrap:anywhere] [&>.font-mono]:leading-none [&>code]:leading-none">
              {r.v}
            </dd>
          </div>
        ))}
      </dl>
    )
  }
  return (
    <dl className={cn('m-0 grid gap-x-6 gap-y-3.5', across(rows.length, 'board'))}>
      {rows.map((r) => (
        <div key={r.k} className="flex min-w-0 flex-col">
          <dt className="text-note text-muted-foreground">{r.k}</dt>
          <dd className="m-0 text-body font-semibold tabular-nums [overflow-wrap:anywhere]">
            {r.v}
          </dd>
        </div>
      ))}
    </dl>
  )
}
