import { Link, type NavigateOptions } from '@tanstack/react-router'
import { ChevronRight } from 'lucide-react'
import { Fragment, type KeyboardEvent, type ReactNode } from 'react'
import { cn } from '../../lib/cn'
import { DASH } from '../../lib/format'
import { ARM_MS, ArmedConfirm } from '../armed-confirm'
import { Copy } from '../copy'
import { MONO } from '../tokens'
import { Button } from '../ui/button'
import { Input } from '../ui/input'
import { useArmed } from '../use-armed'

// What a device's page is built from: a detail (its name in a column of its own, facts beside it),
// and a group of settings (a name and a sentence, the control at the right).

/** Whatever the facts begin and end with, their first and last line stand where a line of text would. */
const FLUSH = cn(
  // A chart or a picture has no line for the name to stand on: their tops meet.
  '[&:has(>[data-tall]:first-child)]:self-start',
  '[&>dl:first-child>div:first-child]:min-h-0 [&>dl:first-child>div:first-child]:pt-0 [&>dl:first-child>div:first-child:not(:last-child)]:pb-3',
  '[&>dl:last-child>div:last-child]:min-h-0 [&>dl:last-child>div:last-child]:pb-0',
  '[&>[data-levels]:first-child>li:first-child>div]:min-h-0 [&>[data-levels]:first-child>li:first-child>div]:pt-0 [&>[data-levels]:first-child>li:first-child>div]:pb-3',
  // On their baseline WebKit gives bars more height than they take, so they stand 2px down instead.
  '@min-[48rem]/page:[&:has(>[data-levels]:first-child)]:self-start @min-[48rem]/page:[&:has(>[data-levels]:first-child)]:pt-0.5',
  // Two lists of facts read as one.
  '[&>[data-levels]+dl]:-mt-4 [&>[data-levels]+dl]:border-t [&>[data-levels]+dl]:border-border',
)

/** One subject of the page: its name at the left, what there is to say beside it. */
export function Details({
  title,
  place,
  note,
  aside,
  children,
}: {
  title: string
  place: string
  /** One quiet line under the name. */
  note?: ReactNode
  aside?: ReactNode
  children: ReactNode
}) {
  return (
    <section
      data-place={place}
      className="grid min-w-0 scroll-mt-6 gap-x-10 gap-y-3 border-border border-t py-6 first-of-type:border-t-0 first-of-type:pt-0 @min-[48rem]/page:grid-cols-[200px_minmax(0,1fr)] @min-[48rem]/page:items-baseline"
    >
      <header className="flex min-w-0 flex-wrap items-baseline justify-between gap-x-4 gap-y-1 @min-[48rem]/page:flex-col @min-[48rem]/page:justify-start">
        <h2 className="m-0 text-detail">{title}</h2>
        {note !== undefined && <p className="m-0 text-ui text-muted-foreground">{note}</p>}
        {aside !== undefined && <div className="text-ui text-muted-foreground">{aside}</div>}
      </header>
      <div className={cn('@container/board flex min-w-0 flex-col gap-4', FLUSH)}>{children}</div>
    </section>
  )
}

export type LineRow = {
  k: ReactNode
  v?: ReactNode
  /** In place of `v`: something to copy. A long one stands whole on a line of its own. */
  code?: string | null
  sub?: ReactNode | undefined
  id?: string
}

/** Past this a key or an address no longer fits beside its name. */
const LONG = 34

/** Those with an answer: a dash says nothing. */
export const known = <T extends { v?: ReactNode }>(rows: T[]): T[] =>
  rows.filter((r) => r.v !== DASH)

/** Facts one a row: the name left, the value right. One nobody knows is left out. */
export function Lines({ rows }: { rows: LineRow[] }) {
  return (
    <dl className="m-0">
      {known(rows).map((r, i) => (
        <div
          key={r.id ?? (typeof r.k === 'string' ? r.k : String(i))}
          className="flex min-h-12 flex-wrap items-center justify-between gap-x-6 gap-y-0.5 border-border border-b py-2 last:border-b-0"
        >
          <dt className="min-w-0 flex-[1_1_5.25rem] text-balance text-body font-semibold wrap-anywhere">
            {r.k}
          </dt>
          <dd className="m-0 max-w-full min-w-0 text-body text-muted-foreground tabular-nums [overflow-wrap:anywhere]">
            {r.code === undefined ? (
              r.v
            ) : r.code !== null && r.code.length > LONG ? (
              <CopyEdge text={r.code} />
            ) : (
              <Code copy>{r.code}</Code>
            )}
          </dd>
          {r.code != null && r.code.length > LONG && (
            <dd className={cn(MONO, '-mt-1 m-0 basis-full pb-1 text-note text-muted-foreground')}>
              {r.code}
            </dd>
          )}
          {r.sub !== undefined && (
            <dd className="m-0 basis-full text-ui text-muted-foreground">{r.sub}</dd>
          )}
        </div>
      ))}
    </dl>
  )
}

/** A row that opens something: what it is, how it is, and a chevron. */
export function OpenRow({
  to,
  face,
  name,
  sub,
  side,
}: {
  to: NavigateOptions
  face?: ReactNode
  name: ReactNode
  sub?: ReactNode
  side?: ReactNode
}) {
  return (
    <li className="border-border border-t first:border-t-0">
      <Link
        {...to}
        data-row=""
        className="-mx-3 flex min-h-13 items-center gap-3.5 rounded-lg px-3 py-2 text-foreground no-underline hover:bg-raised hover:no-underline max-rail:min-h-[58px]"
      >
        {face}
        <span className="flex min-w-0 flex-1 flex-col">
          <b className="truncate text-body font-semibold">{name}</b>
          {sub !== undefined && (
            <span className="text-ui text-muted-foreground wrap-anywhere rail:truncate">{sub}</span>
          )}
        </span>
        {side !== undefined && (
          <span className="flex max-w-[45%] flex-none items-center gap-2 text-ui text-muted-foreground">
            {typeof side === 'string' ? <span className="truncate">{side}</span> : side}
          </span>
        )}
        <ChevronRight className="size-4 flex-none text-faint" />
      </Link>
    </li>
  )
}

/** A picture in a small square, for a row. */
export function Face({ src, invert = false }: { src: string; invert?: boolean }) {
  return (
    <span className="grid size-8 flex-none place-items-center rounded-lg bg-raised max-rail:size-9">
      <img src={src} alt="" className={cn('size-5 object-contain', invert && 'dark:invert')} />
    </span>
  )
}

/** The button's picture, not its round, ends where the column does. */
const CopyEdge = ({ text }: { text: string }) => (
  <span className="-mr-1.5 inline-flex max-rail:-mr-2.5">
    <Copy text={text} />
  </span>
)

/** A path breaks after a slash, not inside a name. */
const broken = (s: string): ReactNode =>
  s.split(/(?<=[/\\])(?=.)/).map((part, i, all) => (
    <Fragment key={all.slice(0, i + 1).join('')}>
      {i > 0 && <wbr />}
      {part}
    </Fragment>
  ))

/** An identifier a person may want to copy. */
export function Code({ children, copy = false }: { children: string | null; copy?: boolean }) {
  if (children === null || children === '') return <>Not known</>
  return (
    <span className="inline-flex max-w-full items-center gap-1">
      <span className={cn(MONO, 'min-w-0 text-ui [overflow-wrap:anywhere]')}>
        {broken(children)}
      </span>
      {copy && <CopyEdge text={children} />}
    </span>
  )
}

/** Settings that belong together. */
export function Group({
  title,
  place,
  note,
  children,
}: {
  title: string
  place: string
  note?: ReactNode
  children: ReactNode
}) {
  return (
    <section data-place={place} className="mb-11 min-w-0 scroll-mt-6">
      <h2 className="m-0 text-section">{title}</h2>
      {note !== undefined && <p className="m-0 mt-1 text-ui text-muted-foreground">{note}</p>}
      <div className="mt-3 [&>div+dl]:border-border [&>div+dl]:border-t">{children}</div>
    </section>
  )
}

/** One setting: what it is, a sentence on what it does, and its control at the right. */
export function Setting({
  name,
  what,
  wrong,
  wide = false,
  children,
  below,
}: {
  name: string
  what?: ReactNode
  /** Said in its place, in the colour of a failure. */
  wrong?: ReactNode
  /** The control is a field, or two: it drops under the words where the page is narrow. */
  wide?: boolean
  children?: ReactNode
  /** What the control opened, the width of the row. */
  below?: ReactNode
}) {
  const said = wrong ?? what
  return (
    <div className="border-border border-t py-3.5 first:border-t-0">
      <div
        className={cn(
          'flex items-center gap-x-6 gap-y-3',
          wide && '@max-[36rem]/page:flex-col @max-[36rem]/page:items-stretch',
        )}
      >
        <div className="min-w-0 flex-1">
          <p className="m-0 text-body font-semibold">{name}</p>
          {said !== undefined && (
            <p
              className={cn(
                'm-0 max-w-[56ch] text-ui',
                wrong == null ? 'text-muted-foreground' : 'text-danger-ink',
              )}
            >
              {said}
            </p>
          )}
        </div>
        {children !== undefined && (
          <div
            className={cn(
              'flex flex-none flex-wrap items-center justify-end gap-2',
              wide && '@max-[36rem]/page:justify-between',
            )}
          >
            {children}
          </div>
        )}
      </div>
      {below}
    </div>
  )
}

/** A setting whose button says what it costs before it does it. */
export function Costly({
  name,
  what,
  label,
  cost,
  busy,
  danger = false,
  onConfirm,
}: {
  name: string
  what?: ReactNode
  label: string
  cost: string
  busy: boolean
  danger?: boolean
  onConfirm: () => void
}) {
  const [armed, arm, disarm] = useArmed(ARM_MS)
  return (
    <Setting
      name={name}
      what={what}
      below={
        armed && (
          <ArmedConfirm
            cost={cost}
            confirm={label}
            disabled={busy}
            onCancel={disarm}
            onConfirm={() => {
              disarm()
              onConfirm()
            }}
            className="mt-3 flex flex-col items-start gap-3 rounded-xl bg-raised p-4"
          />
        )
      }
    >
      <Button
        size="sm"
        variant="outline"
        disabled={busy}
        aria-expanded={armed}
        onClick={armed ? disarm : arm}
        className={danger ? 'text-danger-ink' : undefined}
      >
        {label}…
      </Button>
    </Setting>
  )
}

/** Nothing to show, in one line. */
export function Nothing({ children }: { children: ReactNode }) {
  return <p className="m-0 text-body text-muted-foreground">{children}</p>
}

/** Something is wrong, in one line. */
export function Wrong({ children }: { children: ReactNode }) {
  return <p className="m-0 text-body text-danger-ink">{children}</p>
}

/** Saved on leaving the field, or with Enter. */
export function Field({
  label,
  value,
  placeholder,
  maxLength,
  disabled,
  invalid = false,
  narrow = false,
  onChange,
  onDone,
}: {
  label: string
  value: string
  placeholder?: string
  maxLength?: number
  disabled: boolean
  invalid?: boolean
  narrow?: boolean
  onChange: (v: string) => void
  onDone: () => void
}) {
  return (
    <Input
      className={cn('max-w-full', narrow ? 'w-24' : 'w-[17rem] @max-[36rem]/page:w-full')}
      value={value}
      placeholder={placeholder}
      maxLength={maxLength}
      disabled={disabled}
      aria-label={label}
      aria-invalid={invalid}
      onChange={(e) => onChange(e.target.value)}
      onBlur={onDone}
      onKeyDown={(e: KeyboardEvent<HTMLInputElement>) => {
        if (e.key === 'Enter') e.currentTarget.blur()
      }}
    />
  )
}

/** Where a group of settings stands, for a note about it. */
export const PLACE = (group: string) => `device/settings#${group}`

/** Something folded away: a press opens it under its name, and one more closes it. */
export function Fold({
  title,
  className,
  children,
}: {
  title: ReactNode
  className?: string
  children: ReactNode
}) {
  return (
    <details className={cn('group/fold text-ui', className)}>
      <summary className="-ml-0.5 inline-flex min-h-8 cursor-pointer list-none items-center gap-1 rounded-sm text-muted-foreground transition-colors duration-[120ms] hover:text-foreground max-rail:min-h-11 [&::-webkit-details-marker]:hidden">
        <ChevronRight
          aria-hidden="true"
          className="size-4 flex-none transition-transform duration-150 group-open/fold:rotate-90 motion-reduce:transition-none"
        />
        {title}
      </summary>
      {children}
    </details>
  )
}
