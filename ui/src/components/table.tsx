import { ChevronDownIcon } from 'lucide-react'
import type { ReactNode } from 'react'
import { cn } from '../lib/cn'
import { type Tone, toneStyle } from '../lib/tone'

// The table: every list of things read down its columns, with one column grid shared by the head and
// every row.
//
//   <ul className={TABLE}>
//     <li className={cn(GRID, TABLE_HEAD)}>…labels…</li>
//     <li className={cn(GRID, TABLE_ROW)}>…cells…</li>
//     <TableGroup title="Control plane" note="Declared in Nix" />
//     <li className={cn(GRID, TABLE_ROW)}>…</li>
//   </ul>
//
// GRID is the caller's: `grid items-center gap-x-6 grid-cols-[…]`, one constant per table, stepping
// columns away with `@max-[NNrem]/table:` queries against the table's own width.
//
// What repeats down a column recedes (second ink, no icon); only what differs gets ink or colour.

/** The table. A query container named `table`; rows stand on the page's own edges. */
export const TABLE = '@container/table m-0 list-none p-0'

/** The labels row. `items-center` is its own: a table whose rows wrap sets `items-start` on the GRID. */
export const TABLE_HEAD =
  'table-head h-8 items-center border-border border-b text-note font-normal text-muted-foreground [&>th]:font-normal'

/** A row: a line above all but the first, and one after the last. */
export const TABLE_ROW =
  'group/row relative isolate min-h-11 border-border border-t py-2 text-ui first:border-t-0 [.table-head+&]:border-t-0 [[data-group]+&]:border-t-0 [&>td]:py-1.5'

/** A row that is a link (stretch an anchor inside with TABLE_LINK). The fill goes past both edges. */
export const TABLE_ROW_LINK =
  'before:-z-10 before:-inset-x-3 before:-inset-y-px before:absolute before:rounded-lg before:transition-colors before:duration-[120ms] hover:before:bg-raised active:before:bg-press has-[:is(a,button):focus-visible]:before:bg-raised has-[:is(a,button):focus-visible]:before:ring-2 has-[:is(a,button):focus-visible]:before:ring-ring'

/** A `<tr>` that opens in place, filled past both edges while it is open (`aria-expanded` inside it). A
 *  layer of its own on the first cell: one on the row would count as a cell. */
export const TR_OPENS =
  'cursor-pointer [&>td:first-child]:before:absolute [&>td:first-child]:before:-inset-x-3 [&>td:first-child]:before:inset-y-0 [&>td:first-child]:before:-z-10 [&>td:first-child]:before:rounded-lg [&>td:first-child]:before:transition-colors [&>td:first-child]:before:duration-[120ms] hover:[&>td:first-child]:before:bg-raised active:[&>td:first-child]:before:bg-press has-[[aria-expanded=true]]:[&>td:first-child]:before:bg-raised'

/** An anchor whose hit area is its whole row (the row must be `relative`). */
export const TABLE_LINK =
  'text-inherit no-underline outline-none after:absolute after:inset-0 hover:no-underline'

/** The first cell: what the row is. */
export const CELL_NAME = 'truncate text-ui font-semibold text-foreground'
/** A second line under the name. */
export const CELL_SUB = 'm-0 truncate text-note text-muted-foreground'
/** A quiet value: a time, a count, a repeated word. */
export const CELL_QUIET = 'text-ui text-muted-foreground tabular-nums'
/** An identifier: host, digest, path. */
export const CELL_MONO = 'min-w-0 truncate font-mono text-note text-muted-foreground'

/** An empty table says so in one row. */
export const TABLE_EMPTY = 'm-0 text-muted-foreground'

/** A group inside a table: its name, a note, and the line its rows start from. */
export function TableGroup({
  title,
  note,
  aside,
  tone,
  className,
}: {
  title: ReactNode
  note?: ReactNode
  /** A group that is itself an exception (orphans, failures): its title takes the tone. */
  tone?: Tone
  aside?: ReactNode
  className?: string
}) {
  return (
    <li
      data-group=""
      className={cn(
        'flex min-h-10 flex-wrap content-end items-baseline gap-x-2.5 border-border border-b pt-4 pb-2 text-ui first:pt-0',
        className,
      )}
    >
      <span
        className={cn(
          'font-semibold',
          tone === undefined ? 'text-foreground' : 'text-(--tone-ink)',
        )}
        style={tone === undefined ? undefined : toneStyle(tone)}
      >
        {title}
      </span>
      {note !== undefined && <span className="text-balance text-muted-foreground">{note}</span>}
      {aside !== undefined && <span className="ml-auto flex items-center">{aside}</span>}
    </li>
  )
}

/** A heading above a table or a group of sections. */
export const SECTION_TITLE =
  'mt-11 mb-3.5 flex flex-wrap items-baseline gap-x-2.5 text-section text-foreground first:mt-0'
/** The line under a SECTION_TITLE. */
export const SECTION_NOTE = '-mt-3 mb-3.5 text-ui text-muted-foreground'

/** A closer row, for a long list of short identifiers. In place of TABLE_ROW, never beside it. */
export const TABLE_ROW_DENSE = TABLE_ROW.replace('min-h-11', 'min-h-9').replace('py-2 ', 'py-1.5 ')

/** The end of a long table: what is not shown, and the way to it. */
export function TableMore({
  open,
  onToggle,
  more,
  less,
}: {
  open: boolean
  onToggle: () => void
  /** What the hidden rows are. */
  more: string
  less: string
}) {
  return (
    <li className="flex min-h-11 items-center">
      <button
        type="button"
        className="relative inline-flex cursor-pointer items-center gap-1 border-0 bg-transparent p-0 text-ui font-medium text-muted-foreground transition-colors hover:text-foreground"
        aria-expanded={open}
        onClick={onToggle}
      >
        {open ? less : more}
        <ChevronDownIcon
          className={cn('size-3.5 transition-transform duration-150', open && 'rotate-180')}
        />
        <span className="absolute -inset-3" aria-hidden="true" />
      </button>
    </li>
  )
}
