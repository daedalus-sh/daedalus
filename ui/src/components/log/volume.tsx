import { type PointerEvent, useRef, useState } from 'react'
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

/**
 * How many lines over the time, with what is wrong on top. Drag over it to look closer; a press takes
 * the one bar. What happened to the service in this time stands under it.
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
  onPick: (between: [number, number]) => void
}) {
  const box = useRef<HTMLDivElement>(null)
  const [drag, setDrag] = useState<[number, number] | null>(null)
  const [over, setOver] = useState<Bar | Mark | null>(null)
  const first = bars[0]
  const last = bars.at(-1)
  if (first === undefined || last === undefined) return null
  const from = first.from
  const span = last.to - from
  const peak = Math.max(1, ...bars.map((b) => b.all))
  const at = (e: PointerEvent) => {
    const r = box.current?.getBoundingClientRect()
    if (r === undefined || r.width === 0) return from
    return from + Math.min(1, Math.max(0, (e.clientX - r.left) / r.width)) * span
  }
  const barAt = (t: number) => bars.find((b) => t >= b.from && t < b.to) ?? last
  const place = (t: number) => `${String(Math.min(100, Math.max(0, ((t - from) / span) * 100)))}%`
  const shown: [number, number] | null =
    drag === null ? picked : [Math.min(...drag), Math.max(...drag)]
  return (
    <figure className="m-0">
      <figcaption
        className={cn(
          'mb-1.5 min-h-4 truncate text-right text-axis tabular-nums',
          over === null ? 'text-muted-foreground' : 'text-foreground',
        )}
      >
        {over === null
          ? `Peak ${num(peak)}`
          : 'label' in over
            ? `${clockAt(over.at)}: ${over.label}`
            : sayBar(over)}
      </figcaption>
      <div
        ref={box}
        role="img"
        aria-label={`Lines over time, at most ${num(peak)} in a bar`}
        className="relative flex h-16 cursor-crosshair touch-pan-y select-none items-end gap-0.5 border-input border-b"
        onPointerDown={(e) => {
          if (e.button !== 0) return
          e.currentTarget.setPointerCapture(e.pointerId)
          setDrag([at(e), at(e)])
        }}
        onPointerMove={(e) => {
          const t = at(e)
          setOver(barAt(t))
          if (drag !== null) setDrag([drag[0], t])
        }}
        onPointerLeave={() => setOver(null)}
        onPointerCancel={() => setDrag(null)}
        onPointerUp={() => {
          if (drag === null) return
          const a = barAt(Math.min(...drag))
          const b = barAt(Math.max(...drag))
          setDrag(null)
          onPick([Math.floor(a.from), Math.ceil(b.to)])
        }}
      >
        {bars.map((b) => {
          const out = shown !== null && (b.to <= shown[0] || b.from >= shown[1])
          return (
            <span
              key={b.from}
              className={cn(
                'flex min-w-0 flex-1 flex-col justify-end gap-px overflow-hidden rounded-t-[3px]',
                out && 'opacity-30',
                over === b && 'opacity-75',
              )}
              style={{ height: b.all === 0 ? 0 : `max(2px, ${String((b.all / peak) * 100)}%)` }}
            >
              {b.error > 0 && <Part n={b.error} of={b.all} className="bg-danger" />}
              {b.warn > 0 && <Part n={b.warn} of={b.all} className="bg-warning" />}
              <span className="min-h-0 flex-1 bg-chart-1" />
            </span>
          )
        })}
        {drag !== null && shown !== null && (
          <span
            aria-hidden="true"
            className="pointer-events-none absolute inset-y-0 rounded bg-foreground/10"
            style={{
              left: place(shown[0]),
              width: `calc(${place(shown[1])} - ${place(shown[0])})`,
            }}
          />
        )}
      </div>
      {marks.length > 0 && (
        <div className="relative h-3.5">
          {marks.map((m) => (
            <button
              key={`${String(m.at)} ${m.label}`}
              type="button"
              aria-label={`${clockAt(m.at)}: ${m.label}`}
              title={m.label}
              className="-translate-x-1/2 absolute top-0 grid size-3.5 cursor-pointer place-items-center border-0 bg-transparent p-0"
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
      <div className="mt-1.5 flex justify-between text-axis text-muted-foreground tabular-nums">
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
