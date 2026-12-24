import { type PointerEvent, type ReactNode, useState } from 'react'
import { AXIS } from '../tokens'
import { Trend } from '../viz'

/** One figure and how it went: its value now, the most it was, and the line with a reading under the pointer. */
export function Level({
  title,
  now,
  values,
  say,
  from,
  span,
}: {
  title: string
  now: ReactNode
  /** The oldest first. */
  values: readonly (number | null)[] | null
  /** A value in words. */
  say: (v: number) => string
  /** The first moment, in words. */
  from: string
  /** The seconds the line covers, up to now. */
  span: number
}) {
  const [at, setAt] = useState<number | null>(null)
  const line = (values ?? []).filter((v): v is number => v !== null)
  const most = line.length === 0 ? null : Math.max(...line)
  const move = (e: PointerEvent<HTMLDivElement>) => {
    const box = e.currentTarget.getBoundingClientRect()
    const over = Math.round(((e.clientX - box.left) / box.width) * (line.length - 1))
    const i = Math.min(Math.max(over, 0), line.length - 1)
    // A finger lets go of a reading by pressing it again.
    setAt(e.type === 'pointerdown' && e.pointerType !== 'mouse' && i === at ? null : i)
  }
  const read = at === null ? undefined : line[at]
  const when =
    at === null
      ? ''
      : new Date(Date.now() - (1 - at / (line.length - 1)) * span * 1000).toLocaleTimeString([], {
          hour: '2-digit',
          minute: '2-digit',
          hour12: false,
        })
  return (
    <div className="min-w-0">
      <h3 className="m-0 font-semibold text-body text-foreground">{title}</h3>
      <p className="m-0 truncate font-bold text-section tabular-nums">{now}</p>
      <p className="m-0 mb-1 text-right text-axis text-muted-foreground tabular-nums">
        {read !== undefined ? `${when}: ${say(read)}` : most !== null ? `Peak ${say(most)}` : ' '}
      </p>
      <div
        className="relative touch-pan-y select-none"
        onPointerDown={line.length > 1 ? move : undefined}
        onPointerMove={line.length > 1 ? move : undefined}
        onPointerLeave={(e) => e.pointerType === 'mouse' && setAt(null)}
      >
        {values === null ? (
          <div className="h-[72px] border-input border-b" />
        ) : (
          <Trend values={line} empty="Not measured" />
        )}
        {at !== null && line.length > 1 && (
          <span
            aria-hidden="true"
            className="pointer-events-none absolute inset-y-0 w-px bg-faint"
            style={{ left: `${String((at / (line.length - 1)) * 100)}%` }}
          />
        )}
      </div>
      <p className={`${AXIS} mt-1.5`}>
        <span>{from}</span>
        <span>Now</span>
      </p>
    </div>
  )
}
