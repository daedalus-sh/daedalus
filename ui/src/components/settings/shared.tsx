import type { ReactNode } from 'react'

import type { SourceMeta } from '../../core/settings/types'
import { cn } from '../../lib/cn'
import { Ago, When } from '../ago'
import { TABLE } from '../table'
import { Skeleton } from '../ui/skeleton'
import { Chip, Section as Titled } from '../viz'

// What the settings tabs, Profile and the enrolment page are built from: sections of rows, a name and
// its value or control, with the prose that explains a section folded behind its ⓘ.

export const MONO = 'font-mono text-ui [overflow-wrap:anywhere]'

/** A tab's column of sections. */
export const SECTIONS = 'flex flex-col gap-11'

/** The sentence under a section: what the rows above it mean, or what to do. Folds behind the ⓘ. */
export const NOTE = 'explain m-0 max-w-[72ch] text-ui text-subdued'

/**
 * NOTE's look without the `explain` marker: a state or an instruction, always
 * visible. Prose that explains folds; a result ("Saved."), a failure, a
 * warning or the one instruction a form needs does not.
 */
export const NOTE_SHOWN = 'm-0 max-w-[72ch] text-ui text-subdued'

/** The quieter line under a value: when it was read, what it was, what it needs. */
export const ASIDE = 'text-note text-muted-foreground'

/** ASIDE for a line that only explains a control: folded behind the section's ⓘ with the rest. */
export const HINT = `explain ${ASIDE} max-w-[64ch]`

/** A field in a settings row. */
export const CONTROL_H = 'w-full max-w-[20rem]'

/** The filled box a disclosed form or an armed confirm sits in. */
export const INSET = 'flex flex-col gap-3 rounded-xl bg-raised p-4'

/** The notes and actions under a section's rows. Hidden when it holds only folded prose. */
export const BAND = cn(
  'flex min-w-0 flex-col gap-3 border-border border-t py-4 first:border-t-0 first:pt-0 empty:hidden',
  '[[data-folded]>&:not(:has(>:not(.explain)))]:hidden',
)

/** A band of its own, for a block passed as a section's `body`. */
export function Band({ children, className }: { children: ReactNode; className?: string }) {
  return <div className={cn(BAND, className)}>{children}</div>
}

const ROW_GRID = cn(
  'grid min-h-12 grid-cols-[minmax(0,11rem)_minmax(0,1fr)] items-center gap-x-6',
  '@max-[48rem]/table:grid-cols-[minmax(0,9rem)_minmax(0,1fr)] @max-[48rem]/table:gap-x-4',
  '@max-[30rem]/table:grid-cols-1 @max-[30rem]/table:gap-y-1.5',
)

/** Rows: the name in a column of its own, the value beside it; over it on a phone. */
export function Rows({ rows }: { rows: { k: string; v: ReactNode }[] }) {
  return (
    <dl className="m-0 border-border border-t first:border-t-0">
      {rows.map((r) => (
        <div key={r.k} className={cn(ROW_GRID, 'border-border border-b py-2.5 last:border-b-0')}>
          <dt className="text-body font-semibold">{r.k}</dt>
          <dd className="m-0 min-w-0 text-ui [overflow-wrap:anywhere]">{r.v}</dd>
        </div>
      ))}
    </dl>
  )
}

/** A value and the quieter lines under it — a commit and its date, a status and its reason. */
export function Stack({ children, className }: { children: ReactNode; className?: string }) {
  return (
    <span className={cn('inline-flex max-w-full flex-col items-start gap-[0.15rem]', className)}>
      {children}
    </span>
  )
}

/** One line of a value: a chip and a word, a value and its unit — wrapping when the row is narrow. */
export function Line({ children, className }: { children: ReactNode; className?: string }) {
  return (
    <span className={cn('inline-flex flex-wrap items-center gap-2', className)}>{children}</span>
  )
}

/**
 * One section of a settings tab: `rows` first, then `body` drawn edge to edge (a table), then
 * `children` at the foot (the notes and the actions).
 */
export function Section({
  title,
  icon,
  mono,
  description,
  aside,
  rows,
  body,
  children,
  id,
  place,
}: {
  title: ReactNode
  /** The service's own mark, when the section is that service. */
  icon?: string | ReactNode
  /** A logo drawn in black (GitHub's mark): inverted under the dark scheme so it stays visible. */
  mono?: boolean
  description?: ReactNode
  /** A reading at the right of the title line: a count, a state. */
  aside?: ReactNode
  rows?: { k: string; v: ReactNode }[]
  /** Edge-to-edge content between the rows and the foot band. */
  body?: ReactNode
  children?: ReactNode
  id?: string
  place?: string
}) {
  return (
    <Titled
      id={id}
      place={place}
      note={description}
      aside={aside}
      title={
        icon === undefined ? (
          title
        ) : (
          <span className="flex items-center gap-2.5">
            {typeof icon === 'string' ? (
              <img
                src={icon}
                alt=""
                className={cn('size-5 flex-none object-contain', mono === true && 'dark:invert')}
              />
            ) : (
              <span aria-hidden="true" className="inline-flex flex-none [&>*]:size-5">
                {icon}
              </span>
            )}
            {title}
          </span>
        )
      }
    >
      <div className={cn(TABLE, 'flex flex-col')} data-folded="">
        {rows !== undefined && rows.length > 0 && <Rows rows={rows} />}
        {body}
        {children !== undefined && <div className={BAND}>{children}</div>}
      </div>
    </Titled>
  )
}

export function Mono({ children, className }: { children: ReactNode; className?: string }) {
  return <code className={cn(MONO, className)}>{children}</code>
}

/** A stated value in monospace, or an honest "not set". */
export function Value({ v, unit }: { v: string | null | undefined; unit?: string }) {
  if (v === null || v === undefined || v === '') return <Unset />
  // A number with its unit is a quantity, not an identifier: no monospace.
  if (unit !== undefined) {
    return (
      <span className="tabular-nums">
        {v}
        <span className="text-muted-foreground"> {unit}</span>
      </span>
    )
  }
  return <Mono>{v}</Mono>
}

/** A live value still being asked for. */
export function Pending({ className }: { className?: string }) {
  return <Skeleton className={cn('inline-block h-4 w-28 align-middle', className)} />
}

export function Unset({ label = 'not set' }: { label?: ReactNode }) {
  return <span className="text-ui text-muted-foreground">{label}</span>
}

export function ExtLink({ href, children }: { href: string; children?: ReactNode }) {
  return (
    <a
      href={href}
      target="_blank"
      rel="noreferrer"
      className={cn(
        MONO,
        'text-foreground no-underline decoration-foreground/30 underline-offset-[3px] hover:text-foreground hover:underline',
      )}
    >
      {children ?? href}
    </a>
  )
}

/** A commit, the way git log would say it at a glance. */
export function Commit({ rev, subject, at }: { rev: string; subject?: string; at?: string }) {
  return (
    <Stack>
      <Mono>{rev.slice(0, 10)}</Mono>
      {subject !== undefined && subject !== '' && (
        <span className="text-note text-subdued [overflow-wrap:anywhere]">{subject}</span>
      )}
      {at !== undefined && at !== '' && (
        <span className="whitespace-nowrap text-note text-muted-foreground">
          {<When at={at} />}
        </span>
      )}
    </Stack>
  )
}

/**
 * Where a section's facts came from, and whether to believe them — the
 * caption under a tab's last section, pulled up to it.
 *
 * Three states the reader distinguishes and this line has to as well: the
 * producer never ran (nothing to show), it is broken (say what broke), it
 * stopped (the file is older than its timer promises). A clean read states
 * the file and its age and gets out of the way.
 */
export function SourceNote({
  meta,
  file,
  producer,
}: {
  meta: SourceMeta
  /** The file inside the container, e.g. `/export/site.json`. */
  file: string
  /** Who writes it, for the reader who goes looking. */
  producer: string
}) {
  return (
    <p
      className={cn(
        'm-0 -mt-7 flex flex-wrap items-center gap-x-2 gap-y-1 text-note text-muted-foreground',
      )}
    >
      {meta.error !== null ? (
        <>
          <Chip tone="bad">unreadable</Chip>
          <span>
            <Mono>{file}</Mono> — {meta.error}
          </span>
        </>
      ) : !meta.available ? (
        <>
          <Chip tone="muted">not published</Chip>
          <span>
            <Mono>{file}</Mono> has not been written yet — {producer} has not run.
          </span>
        </>
      ) : (
        <>
          {meta.stale && <Chip tone="warn">stale</Chip>}
          <span>
            From <Mono className="text-note">{file}</Mono>, written by {producer}
            {meta.generatedAt !== null && (
              <>
                {' '}
                <Ago at={meta.generatedAt} />
              </>
            )}
            {meta.stale && ' — older than its timer promises; the producer has stopped.'}
          </span>
        </>
      )}
    </p>
  )
}

/* The three form idioms every settings form shares (and the login page
   borrows): the red line under a field, the label above one, and the filled
   box a disclosed form sits in. Here rather than in one of them because a form
   that looked slightly different from the one beside it would read as a
   different kind of thing. */

export const ERROR_NOTE = 'm-0 text-note text-danger-ink'
export const FIELD_LABEL = 'text-body font-semibold'
export const PANEL = 'flex flex-col gap-2 rounded-xl bg-raised p-4'

/** An armed two-step's box (`ArmedConfirm`) on a settings tab. */
export const ARMED_PANEL = 'flex flex-col gap-3 rounded-xl bg-raised p-4'

/** A service that answered, but not with a yes. */
export function Bad({ children }: { children: ReactNode }) {
  return (
    <span className="inline-flex items-center gap-2">
      <Chip tone="bad">failing</Chip>
      <span className="text-note text-subdued">{children}</span>
    </span>
  )
}
