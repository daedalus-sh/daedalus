import { type PointerEvent, useEffect, useRef, useState } from 'react'
import { cn } from '../../lib/cn'
import { num } from '../../lib/format'
import type { Bar } from '../../lib/log-lines'
import { clockAt } from './times'

/** Something that happened in this time: an update, a deploy, a restart. */
export type Mark = { at: number; label: string; bad: boolean }

const plural = (n: number, one: string) => `${num(n)} ${one}${n === 1 ? '' : 's'}`
const sayBar = (b: Bar): string =>
  [
    `${clockAt(b.from)}: ${plural(b.all, 'line')}`,
    b.error > 0 ? plural(b.error, 'error') : null,
    b.warn > 0 ? plural(b.warn, 'warning') : null,
  ]
    .filter((x) => x !== null)
    .join(', ')

/** Several bars in words: their time, and what is in them together. */
const sayBars = (some: readonly Bar[]): string => {
  const first = some[0]
  const last = some.at(-1)
  if (first === undefined || last === undefined) return ''
  if (first === last) return sayBar(first)
  const add = (n: (b: Bar) => number) => some.reduce((a, b) => a + n(b), 0)
  const all = sayBar({
    ...first,
    all: add((b) => b.all),
    error: add((b) => b.error),
    warn: add((b) => b.warn),
  })
  return all.replace(clockAt(first.from), `${clockAt(first.from)} to ${clockAt(last.to)}`)
}

/**
 * How many lines over the time, with what is wrong on top. All of it takes the pointer, the words over
 * and under it too: a press takes the one bar, a drag the bars it went over, and what is taken is let
 * go by pressing it again. What happened to the service in this time stands under it.
 */
export function Volume({
  bars,
  marks,
  picked,
  onPick,
}: {
  bars: readonly Bar[]
  marks: readonly Mark[]
  /** The part that is looked at, when it is not all of it. */
  picked: [number, number] | null
  /** Null is all of it again. */
  onPick: (between: [number, number] | null) => void
}) {
  const box = useRef<HTMLDivElement>(null)
  // Where a drag began and where it is, in bars.
  const [drag, setDrag] = useState<[number, number] | null>(null)
  const [over, setOver] = useState<number | Mark | null>(null)
  const dragging = drag !== null
  useEffect(() => {
    if (!dragging && picked === null) return
    const key = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || e.defaultPrevented) return
      if (e.target instanceof Element && e.target.closest('input,textarea,[role=dialog]')) return
      // A panel or a list that is open takes the key first.
      if (!dragging && document.querySelector('[role=dialog],[role=menu],[role=listbox]')) return
      // The frame's own Esc goes a page up; here it lets go of what is taken.
      e.preventDefault()
      if (dragging) setDrag(null)
      else onPick(null)
    }
    window.addEventListener('keydown', key, true)
    return () => window.removeEventListener('keydown', key, true)
  }, [dragging, picked, onPick])
  const first = bars[0]
  const last = bars.at(-1)
  if (first === undefined || last === undefined) return null
  const from = first.from
  const span = last.to - from
  const peak = Math.max(1, ...bars.map((b) => b.all))
  const at = (e: PointerEvent): number => {
    const r = box.current?.getBoundingClientRect()
    if (r === undefined || r.width === 0) return 0
    const i = Math.floor(((e.clientX - r.left) / r.width) * bars.length)
    return Math.min(bars.length - 1, Math.max(0, i))
  }
  const place = (t: number) => `${String(Math.min(100, Math.max(0, ((t - from) / span) * 100)))}%`
  // The bars are counted anew as time goes, so one is in what was taken when its middle is.
  const taken = (b: Bar): boolean =>
    picked !== null && (b.from + b.to) / 2 >= picked[0] && (b.from + b.to) / 2 < picked[1]
  const reach = (i: number): boolean =>
    drag !== null && i >= Math.min(...drag) && i <= Math.max(...drag)
  const lit = bars.filter((b, i) => (dragging ? reach(i) : taken(b)))
  const overBar = typeof over === 'number' ? bars[over] : undefined
  const words =
    over !== null && typeof over === 'object'
      ? `${clockAt(over.at)}: ${over.label}`
      : dragging
        ? sayBars(lit)
        : overBar !== undefined
          ? sayBar(overBar)
          : null
  return (
    <figure
      className="-mx-3 m-0 cursor-crosshair touch-pan-y select-none px-3"
      // Else a drag over the words marks them.
      onMouseDown={(e) => e.button === 0 && e.preventDefault()}
      onPointerDown={(e) => {
        if (e.button !== 0 || (e.target as Element).closest('button') !== null) return
        e.currentTarget.setPointerCapture(e.pointerId)
        setDrag([at(e), at(e)])
      }}
      onPointerMove={(e) => {
        if ((e.target as Element).closest('button') !== null) return
        const i = at(e)
        setOver(i)
        if (drag !== null && drag[1] !== i) setDrag([drag[0], i])
      }}
      onPointerLeave={() => setOver(null)}
      onPointerCancel={() => setDrag(null)}
      onPointerUp={() => {
        if (drag === null) return
        setDrag(null)
        const a = bars[Math.min(...drag)]
        const b = bars[Math.max(...drag)]
        if (a === undefined || b === undefined) return
        onPick(a === b && taken(a) ? null : [Math.floor(a.from), Math.ceil(b.to)])
      }}
    >
      <figcaption
        className={cn(
          'min-h-4 truncate pb-1.5 text-right text-axis tabular-nums',
          words === null ? 'text-muted-foreground' : 'text-foreground',
        )}
      >
        {words ?? (lit.length > 0 ? sayBars(lit) : `Peak ${num(peak)}`)}
      </figcaption>
      <div
        ref={box}
        role="img"
        aria-label={`Lines over time, at most ${num(peak)} in a bar`}
        className="relative flex h-16 items-end border-input border-b"
      >
        {bars.map((b, i) => (
          <span
            key={b.from}
            className={cn(
              'flex h-full min-w-0 flex-1 items-end px-px',
              reach(i) && 'bg-foreground/[0.07]',
              !dragging && over === i && 'rounded-t-[3px] bg-foreground/[0.05]',
            )}
          >
            <span
              className={cn(
                'flex min-w-0 flex-1 flex-col justify-end gap-px overflow-hidden rounded-t-[3px] transition-opacity duration-150',
                lit.length > 0 && !lit.includes(b) && 'opacity-30',
                lit.length > 0 && !dragging && over === i && !lit.includes(b) && 'opacity-60',
              )}
              style={{ height: b.all === 0 ? 0 : `max(2px, ${String((b.all / peak) * 100)}%)` }}
            >
              {b.error > 0 && <Part n={b.error} of={b.all} className="bg-danger" />}
              {b.warn > 0 && <Part n={b.warn} of={b.all} className="bg-warning" />}
              <span className="min-h-0 flex-1 bg-chart-1" />
            </span>
          </span>
        ))}
      </div>
      {marks.length > 0 && (
        <div className="relative h-3.5">
          {marks.map((m) => (
            <button
              key={`${String(m.at)} ${m.label}`}
              type="button"
              aria-label={`${clockAt(m.at)}: ${m.label}`}
              className="-translate-x-1/2 absolute top-0 grid size-3.5 cursor-pointer place-items-center border-0 bg-transparent p-0 transition-[scale] duration-100 hover:scale-150"
              style={{ left: place(m.at) }}
              onPointerEnter={() => setOver(m)}
              onPointerLeave={() => setOver(null)}
              onClick={() => onPick([Math.floor(m.at - 60), Math.ceil(m.at + 120)])}
            >
              <span className={cn('size-1.5 rotate-45', m.bad ? 'bg-danger' : 'bg-foreground')} />
            </button>
          ))}
        </div>
      )}
      <div className="flex justify-between pt-1.5 text-axis text-muted-foreground tabular-nums">
        <span>{clockAt(from)}</span>
        <span>{Date.now() / 1000 - last.to < 90 ? 'Now' : clockAt(last.to)}</span>
      </div>
    </figure>
  )
}

const Part = ({ n, of, className }: { n: number; of: number; className: string }) => (
  <span
    className={cn('min-h-0.5 flex-none', className)}
    style={{ height: `${String((n / of) * 100)}%` }}
  />
)
