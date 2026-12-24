import { type PointerEvent, type ReactNode, useState } from 'react'
import { cn } from '../lib/cn'
import { num } from '../lib/format'
import { dayOf, timeOf } from '../lib/home'
import { useNow } from './poll'
import { Columns, Trend } from './viz'

/** A chart with its words: what it counts, its one figure, and the first and last moment under it. */
export function Figure({
  title,
  value,
  from,
  to,
  className,
  children,
}: {
  title: string
  value?: ReactNode
  from?: string | undefined
  to?: string | undefined
  className?: string
  children: ReactNode
}) {
  return (
    // Selecting starts on the title too when a drag over the chart does.
    <figure className={cn('m-0 min-w-0 select-none', className)}>
      <figcaption className="mb-2.5 flex items-baseline justify-between gap-3 text-ui">
        <span className="font-semibold text-foreground">{title}</span>
        <span className="text-right text-muted-foreground tabular-nums">{value}</span>
      </figcaption>
      {children}
      {(from !== undefined || to !== undefined) && (
        <p className="m-0 mt-1.5 flex justify-between text-axis text-muted-foreground tabular-nums">
          <span>{from}</span>
          <span>{to}</span>
        </p>
      )}
    </figure>
  )
}

/**
 * A figure read at a steady beat up to now. Its peak stands in the head; under the pointer, the value
 * and the moment it was read.
 */
export function Level({
  title,
  values,
  hours,
  show = (v) => num(v),
  height = 72,
}: {
  title: string
  values: number[]
  /** How far back the first value is. */
  hours: number
  /** A value in words, with its unit. */
  show?: (v: number) => string
  height?: number
}) {
  const [at, setAt] = useState<number | null>(null)
  const now = useNow(true)
  const last = values.length - 1
  const when = (i: number): string => {
    if (now === null) return ''
    const t = (now - ((last - i) / Math.max(last, 1)) * hours * 3_600_000) / 1000
    return hours <= 24 ? timeOf(t) : `${dayOf(t, now)}, ${timeOf(t)}`
  }
  const on = at === null ? undefined : values[at]
  const read = (e: PointerEvent<HTMLDivElement>) => {
    const r = e.currentTarget.getBoundingClientRect()
    const i = Math.max(0, Math.min(last, Math.round(((e.clientX - r.left) / r.width) * last)))
    // A finger lets go of a reading by pressing it again.
    setAt(e.type === 'pointerdown' && e.pointerType !== 'mouse' && i === at ? null : i)
  }
  return (
    <Figure
      title={title}
      value={
        values.length === 0
          ? null
          : at !== null && on !== undefined
            ? `${show(on)} at ${when(at)}`
            : `Peak ${show(Math.max(...values))}`
      }
      from={
        last < 1 || now === null
          ? undefined
          : hours <= 24
            ? `${String(hours)} hours ago`
            : when(0).split(',')[0]
      }
      to={last < 1 ? undefined : 'Now'}
    >
      <div
        className="relative touch-pan-y"
        onPointerDown={read}
        onPointerMove={read}
        onPointerLeave={(e) => e.pointerType === 'mouse' && setAt(null)}
      >
        <Trend values={values} height={height} />
        {at !== null && last > 0 && (
          <span
            aria-hidden="true"
            className="pointer-events-none absolute inset-y-0 w-px bg-foreground"
            style={{ left: `${String((at / last) * 100)}%` }}
          />
        )}
      </div>
    </Figure>
  )
}

/** Two of anything side by side, one under the other where there is no room. */
export const TWO = 'grid grid-cols-2 gap-x-12 gap-y-11 @max-[52rem]/page:grid-cols-1'
/** Three small figures. */
export const THREE =
  'grid grid-cols-3 gap-x-10 gap-y-11 @max-[60rem]/page:grid-cols-2 @max-[40rem]/page:grid-cols-1'

/** A count for each day up to today, as bars. */
export function Daily({
  title,
  days,
  show = (v) => num(v),
  value,
  height = 120,
  empty,
}: {
  title: string
  days: { date: string; value: number | null; failed?: number; display?: string }[]
  /** A value in words, with its unit. */
  show?: (v: number) => string
  /** In the head, instead of the peak. */
  value?: ReactNode
  height?: number
  empty?: string
}) {
  const now = useNow(true)
  const day = (d: string | undefined) =>
    d === undefined || now === null ? d : dayOf(Date.parse(`${d}T12:00`) / 1000, now)
  const most = Math.max(0, ...days.map((d) => d.value ?? 0))
  return (
    <Figure
      title={title}
      value={value ?? (most === 0 ? undefined : `Peak ${show(most)}`)}
      from={day(days[0]?.date)}
      to={day(days.at(-1)?.date)}
    >
      {/* Two weeks of bars reach from edge to edge, over their first and last day. */}
      <div className="[&>div>div]:max-w-none">
        <Columns
          points={days.map((d) => ({
            label: day(d.date) ?? d.date,
            value: d.value ?? 0,
            display: d.display ?? (d.value === null ? 'Not measured' : show(d.value)),
            ...(d.failed === undefined ? {} : { failed: d.failed }),
          }))}
          height={height}
          empty={empty}
        />
      </div>
    </Figure>
  )
}
