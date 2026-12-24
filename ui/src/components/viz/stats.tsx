// The row of figures at the top of a page, and the small parts: the dot and the tag.

import { Children, type ReactNode } from 'react'
import { cn } from '../../lib/cn'
import { num } from '../../lib/format'
import { type Tone, toneStyle } from '../../lib/tone'
import { useIn } from '../service/parts'
import { across } from './across'
import { Spark } from './charts'

/** `StatStrip`'s row. Cells wrap, and share one base line in a row. */
export const STAT_STRIP = '@container/strip mb-11 grid gap-x-6 gap-y-6'

/** One figure. A row of them is as high as its highest, so no line is kept for a caption that is not there. */
export const STAT =
  'grid min-w-0 content-start gap-0.5 [&>svg]:mt-1 [&>svg]:w-full [&>svg]:max-w-[9rem] [&>svg]:self-start'

/** The live readings at the top of a page. */
export function StatStrip({ children }: { children: ReactNode }) {
  if (!useIn('own')) return null
  const n = Children.toArray(children).length
  return <div className={cn(STAT_STRIP, across(n, 'page'))}>{children}</div>
}

/** One reading. `sub` and `spark` share the line under the figure. */
export function Stat({
  label,
  value,
  unit,
  tone,
  spark,
  sub,
  title,
}: {
  label: string
  value: ReactNode
  unit?: string
  /** Only for a reading that can be a fault. */
  tone?: Tone
  spark?: number[]
  sub?: ReactNode
  /** The working behind the number, on hover. */
  title?: string
}) {
  return (
    <div className={STAT} title={title} style={tone === undefined ? undefined : toneStyle(tone)}>
      <span
        className={cn(
          'text-section tabular-nums [overflow-wrap:anywhere]',
          tone !== undefined && 'text-(--tone-ink)',
        )}
      >
        {value}
        {unit !== undefined && (
          <em className="ml-1 text-ui font-normal text-muted-foreground not-italic">{unit}</em>
        )}
      </span>
      <span className="text-ui text-muted-foreground">{label}</span>
      {spark !== undefined && spark.length > 1 ? (
        <Spark values={spark} tone={tone} />
      ) : sub !== undefined ? (
        <span className="text-note text-muted-foreground [text-wrap:pretty]">{sub}</span>
      ) : null}
    </div>
  )
}

/* ── small parts ──────────────────────────────────────────────────────── */

/** How a thing is: 8px. `off` is a ring (off, asleep, not known), `run` turns while it works. */
export type DotState = 'ok' | 'warn' | 'bad' | 'off' | 'run'

export function Dot({
  state,
  label,
  title = label,
  className,
}: {
  state: DotState
  /** Its name for a reader that cannot see it. Without one a word stands beside it. */
  label?: string
  title?: string
  className?: string
}) {
  return (
    <span
      className={cn(
        'inline-block size-2 flex-none self-center rounded-full',
        state === 'ok' && 'bg-success',
        state === 'warn' && 'bg-warning',
        state === 'bad' && 'bg-danger',
        state === 'off' && 'shadow-[inset_0_0_0_1.5px_var(--off)]',
        state === 'run' &&
          '-mx-px size-2.5 animate-spin border-[1.5px] border-muted-foreground border-t-transparent [animation-duration:0.9s] motion-reduce:animate-none',
        className,
      )}
      {...(label === undefined ? { 'aria-hidden': true } : { role: 'img', 'aria-label': label })}
      title={title}
    />
  )
}

const DOT_OF: Record<Tone, DotState> = {
  ok: 'ok',
  accent: 'run',
  info: 'run',
  warn: 'warn',
  bad: 'bad',
  muted: 'off',
}

/** A dot from a verdict: not `on` is the ring, unless the verdict itself says what is wrong. */
export function Pulse({ on, tone = 'ok' }: { on: boolean; tone?: Tone }) {
  return <Dot state={on || tone === 'warn' || tone === 'bad' ? DOT_OF[tone] : 'off'} />
}

/** A tag: a word on a small fill. Only a warning or a failure is coloured. */
export function Chip({
  children,
  tone = 'muted',
  className,
  title,
}: {
  children: ReactNode
  tone?: Tone
  className?: string
  title?: string
}) {
  const loud = tone === 'warn' || tone === 'bad'
  return (
    <span
      className={cn(
        'inline-flex max-w-full items-center gap-1.5 whitespace-nowrap rounded-sm px-1.5 text-axis leading-[1.125rem] font-semibold',
        loud
          ? 'bg-[color-mix(in_srgb,var(--tone)_16%,transparent)] text-(--tone-ink)'
          : 'bg-lifted text-muted-foreground',
        className,
      )}
      title={title}
      style={loud ? toneStyle(tone) : undefined}
    >
      {children}
    </span>
  )
}

/** How many a section holds, after its title. */
export function Count({ n }: { n: number }) {
  return (
    <span className="ml-2 font-normal text-body text-muted-foreground tracking-normal tabular-nums">
      {num(n)}
    </span>
  )
}
