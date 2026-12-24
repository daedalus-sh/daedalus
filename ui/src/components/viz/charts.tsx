// The charts (rules in ./index.ts). Ink on the page: colour is only for what failed or is refused.
import { type ReactNode, useState } from 'react'
import { cn } from '../../lib/cn'
import { num } from '../../lib/format'
import { type Tone, toneStyle } from '../../lib/tone'
import { EMPTY } from '../tokens'

/** The colour of a mark: its own for a warning or a failure, the chart's quiet one for the rest. */
function markStyle(tone: Tone | undefined, plain: string) {
  return tone === 'warn' || tone === 'bad'
    ? toneStyle(tone)
    : { ['--tone' as string]: `var(${plain})` }
}

/* ── one bar ──────────────────────────────────────────────────────────── */

/**
 * How much of something: 4px, ink. Nothing known draws the empty track.
 * `active={false}` is work that stands still, and its bar is grey.
 */
export function Progress({
  pct,
  tone,
  active,
  className,
}: {
  pct: number | null
  tone?: Tone
  active?: boolean
  className?: string
}) {
  const share = pct === null ? 0 : Math.max(0, Math.min(100, pct))
  return (
    <span
      className={cn('block h-1 w-full min-w-0 overflow-hidden rounded-full bg-lifted', className)}
      style={markStyle(tone, active === false ? '--off' : '--foreground')}
    >
      <span
        className="block h-full rounded-full bg-(--tone) transition-[width] duration-[400ms] motion-reduce:transition-none"
        // A little of something is never drawn as nothing.
        style={{ width: share === 0 ? 0 : `max(3px, ${String(share)}%)` }}
      />
    </span>
  )
}

/** What a whole is made of: one 28px bar in greys, dark to light, and a line that names each part. */
export function Parts({
  parts,
  total,
  rest,
}: {
  parts: { label: string; value: number; display: string }[]
  /** The whole, when it is more than the parts: the rest stays empty. */
  total?: number
  /** What the empty part is, by name. */
  rest?: { label: string; display: string }
}) {
  const whole = Math.max(total ?? 0, ...[parts.reduce((n, p) => n + p.value, 0)], 0.0001)
  const ink = [68, 52, 40, 30, 22, 16]
  // The part pointed at, on the bar or by its name: the others step back.
  const [lit, setLit] = useState<string | null>(null)
  const step = (label: string) =>
    cn(
      'transition-opacity duration-[120ms] motion-reduce:transition-none',
      lit !== null && lit !== label && 'opacity-30',
    )
  const shade = (i: number) =>
    `color-mix(in srgb, var(--foreground) ${String(ink[Math.min(i, ink.length - 1)])}%, transparent)`
  return (
    <div className="flex flex-col gap-3">
      <div className="flex h-7 select-none gap-0.5 overflow-hidden rounded-lg bg-lifted">
        {parts.map((p, i) => (
          <span
            key={p.label}
            data-tip-now=""
            className={cn('min-w-[3px]', step(p.label))}
            onPointerEnter={() => setLit(p.label)}
            onPointerLeave={() => setLit(null)}
            style={{ width: `${String((p.value / whole) * 100)}%`, background: shade(i) }}
            title={`${p.label}: ${p.display}`}
          />
        ))}
      </div>
      <ul className="m-0 flex list-none flex-wrap gap-x-5 gap-y-1.5 p-0 text-ui">
        {[...parts, ...(rest === undefined ? [] : [rest])].map((p, i) => (
          <li
            key={p.label}
            className={cn('inline-flex cursor-default items-center gap-2', step(p.label))}
            onPointerEnter={() => setLit(p.label)}
            onPointerLeave={() => setLit(null)}
          >
            <span
              className="size-2.5 flex-none rounded-[3px] bg-lifted"
              style={i < parts.length ? { background: shade(i) } : undefined}
            />
            <span className="text-muted-foreground">{p.label}</span>
            <span className="tabular-nums">{p.display}</span>
          </li>
        ))}
      </ul>
    </div>
  )
}

/* ── the biggest ──────────────────────────────────────────────────────── */

type BarItem = { label: string; value: number; display?: string; tone?: Tone }

/**
 * Which of these is the big one: name left, figure right, a bar under both. Scaled to the largest, not
 * to a sum: the list is the top of a longer one.
 */
export function BarList({
  items,
  tone,
  max,
  empty = 'Nothing yet',
}: {
  items: readonly BarItem[]
  tone?: Tone
  /** The scale, for bars compared across lists. */
  max?: number
  empty?: string
}) {
  if (items.length === 0) return <p className={EMPTY}>{empty}</p>
  const ceiling = max ?? Math.max(...items.map((i) => i.value), 0.0001)
  return (
    <ul className="m-0 flex list-none flex-col gap-2.5 p-0">
      {items.map((i, n) => (
        // Two rows can share a label (two processes of one name) and are still two rows.
        <li key={`${i.label}#${String(n)}`} className="flex min-w-0 flex-col gap-1.5">
          <span className="flex min-w-0 items-baseline justify-between gap-3 text-ui">
            <span className="min-w-0 truncate" title={i.label}>
              {i.label}
            </span>
            <span className="flex-none text-muted-foreground tabular-nums">
              {i.display ?? num(i.value)}
            </span>
          </span>
          <Progress pct={(i.value / ceiling) * 100} tone={i.tone ?? tone} />
        </li>
      ))}
    </ul>
  )
}

/**
 * A row of the biggest with its story: the same name, figure and bar, then what the bar cannot say.
 * `note` answers what a bare name is; `badges` are states that change what the figure means.
 */
export function RankRow({
  name,
  note = null,
  badges = [],
  value,
  max,
  meta,
}: {
  name: string
  note?: string | null
  badges?: readonly { text: string; tone: 'warn' | 'muted'; why?: string }[]
  value: number
  max: number
  meta: ReactNode
}) {
  return (
    <li className="flex min-w-0 flex-col gap-1.5 py-1.5">
      <span className="flex min-w-0 items-baseline justify-between gap-3 text-ui">
        <span className="flex min-w-0 items-baseline gap-2">
          <span
            className={cn(
              'min-w-0 truncate font-semibold',
              note !== null && 'cursor-help border-border border-b border-dotted',
            )}
            title={note ?? name}
          >
            {name}
          </span>
          {badges.map((b) => (
            <em
              key={b.text}
              className={cn(
                'flex-none rounded-sm px-1.5 text-axis font-semibold not-italic',
                b.tone === 'muted'
                  ? 'bg-lifted text-muted-foreground'
                  : 'bg-warning/16 text-warning-ink',
              )}
              title={b.why ?? note ?? undefined}
            >
              {b.text}
            </em>
          ))}
        </span>
        <span className="flex-none tabular-nums">{num(value)}</span>
      </span>
      <Progress pct={(value / Math.max(max, 0.0001)) * 100} />
      {meta !== null && (
        <span className="flex min-w-0 flex-wrap gap-x-1.5 text-note text-muted-foreground tabular-nums [&>span+span]:before:mr-1.5 [&>span+span]:before:content-['·']">
          {meta}
        </span>
      )}
    </li>
  )
}

/* ── over time ────────────────────────────────────────────────────────── */

/** Something read at a steady beat: a line in ink over a faint area, on a base line. */
export function Trend({
  values,
  tone,
  height = 72,
  empty = 'Nothing yet',
  say,
}: {
  values: number[]
  tone?: Tone
  height?: number
  empty?: string
  /** What it was at one of them, said where the pointer is. */
  say?: (value: number, index: number) => string
}) {
  if (values.length < 2) return <p className={EMPTY}>{empty}</p>
  const w = 600
  const max = Math.max(...values, 0.0001)
  const step = w / (values.length - 1)
  const y = (v: number) => height - (v / max) * (height - 4) - 2
  const line = values.map((v, i) => `${(i * step).toFixed(1)},${y(v).toFixed(1)}`).join(' ')
  const drawn = (
    <svg
      className="block w-full select-none border-input border-b"
      viewBox={`0 0 ${String(w)} ${String(height)}`}
      preserveAspectRatio="none"
      style={{ ...markStyle(tone, '--foreground'), height }}
      aria-hidden="true"
    >
      <polygon
        points={`0,${String(height)} ${line} ${String(w)},${String(height)}`}
        className="fill-(--tone) opacity-5"
      />
      <polyline
        points={line}
        className="fill-none stroke-(--tone)"
        strokeWidth="1.5"
        strokeLinejoin="round"
        vectorEffect="non-scaling-stroke"
      />
    </svg>
  )
  if (say === undefined) return drawn
  // A part of the chart for each reading, or for as many as a pointer tells apart.
  const parts = Math.min(values.length, 96)
  return (
    <div className="relative select-none">
      {drawn}
      <div className="absolute inset-0 flex">
        {Array.from({ length: parts }, (_, n) => {
          const i = Math.round((n / (parts - 1)) * (values.length - 1))
          const v = values[i] ?? 0
          const left = `${String((n / (parts - 1)) * 100)}%`
          return (
            <span
              key={i}
              data-tip-now=""
              title={say(v, i)}
              className="group/at relative min-w-0 flex-1"
            >
              <span
                className="absolute inset-y-0 w-px bg-foreground/25 opacity-0 group-hover/at:opacity-100"
                style={{ left }}
              />
              <span
                className="absolute size-[7px] -translate-1/2 rounded-full bg-foreground opacity-0 ring-2 ring-background group-hover/at:opacity-100"
                style={{ left, top: y(v) }}
              />
            </span>
          )
        })}
      </div>
    </div>
  )
}

/**
 * The shape of a short series, scaled to its own band: a steady 83 MB is a flat line, not a full box.
 * A band under 2% of its middle is noise, and is drawn flat.
 */
export function Spark({
  values,
  tone,
  width = 64,
  height = 18,
}: {
  values: number[]
  tone?: Tone
  width?: number
  height?: number
}) {
  if (values.length < 2) return null
  const lo = Math.min(...values)
  const hi = Math.max(...values)
  const mid = (lo + hi) / 2
  const flat = mid === 0 || (hi - lo) / Math.abs(mid) < 0.02
  const step = width / (values.length - 1)
  const pts = values.map((v, i) => {
    const y = flat ? height / 2 : height - 1.5 - ((v - lo) / (hi - lo)) * (height - 3)
    return `${(i * step).toFixed(1)},${y.toFixed(1)}`
  })
  return (
    // No width of its own: the box it lands in decides.
    <svg
      className="h-4 self-end stroke-(--tone)"
      viewBox={`0 0 ${String(width)} ${String(height)}`}
      preserveAspectRatio="none"
      style={markStyle(tone, '--foreground')}
      aria-hidden="true"
    >
      <polyline
        points={pts.join(' ')}
        fill="none"
        strokeWidth="1.5"
        vectorEffect="non-scaling-stroke"
      />
    </svg>
  )
}

export type Day = { label: string; state: 'ok' | 'warn' | 'bad' | 'none'; note?: string }

/** Thirty days, one mark each: how it went, oldest first. `inline` is the row's size. */
export function Days({ days, inline = false }: { days: Day[]; inline?: boolean }) {
  return (
    <div
      className={cn(
        'flex select-none gap-[3px]',
        inline ? 'h-[18px] w-[170px] gap-0.5' : 'h-7 w-full',
      )}
      role="img"
      aria-label={dayWords(days)}
    >
      {days.map((d) => (
        <span
          key={d.label}
          data-tip-now=""
          title={d.note === undefined ? d.label : `${d.label}: ${d.note}`}
          className={cn(
            'min-w-0 flex-1 rounded-[3px] transition-opacity duration-[120ms] hover:opacity-75 motion-reduce:transition-none',
            d.state === 'ok' && 'bg-chart-1',
            d.state === 'warn' && 'bg-warning',
            d.state === 'bad' && 'bg-danger',
            d.state === 'none' && 'bg-lifted',
          )}
        />
      ))}
    </div>
  )
}

function dayWords(days: Day[]): string {
  const off = days.filter((d) => d.state === 'bad' || d.state === 'warn').length
  return off === 0
    ? `${String(days.length)} days, all fine`
    : `${String(days.length)} days, ${String(off)} with trouble`
}
