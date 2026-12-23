import { type ReactNode, useState } from 'react'
import { num } from '../../lib/format'
import { type Tone, toneStyle } from '../../lib/tone'
import { EMPTY } from '../tokens'
import { Button } from '../ui/button'

/** A ranked list with a proportion bar. The ranking is the information. */
export function Bars({
  rows,
  total,
  tone,
}: {
  rows: { key: string; label: ReactNode; count: number }[]
  total: number
  /** One per board, so four lists side by side stay tellable apart. */
  tone: Tone
}) {
  const [all, setAll] = useState(false)
  if (rows.length === 0) return <p className={EMPTY}>Nothing recorded.</p>
  // Scaled against the top row, not the grand total: with one dominant source
  // every other bar would round to an invisible sliver, and the point of the
  // bar is to compare the rows to each other.
  const top = Math.max(...rows.map((r) => r.count), 1)
  return (
    <div className="flex flex-col gap-2" style={toneStyle(tone)}>
      {(all ? rows : rows.slice(0, FIRST)).map((r) => (
        // The label column can shrink to nothing before the bar or the count
        // do — a truncated user-agent is readable, a 3px bar is not.
        <div
          key={r.key}
          className="grid grid-cols-[minmax(0,1fr)_5.5rem_5.5rem] items-center gap-3 text-ui max-[34rem]:grid-cols-[minmax(0,1fr)_3.5rem_5rem]"
        >
          <span className="flex min-w-0 items-center gap-1.5 overflow-hidden text-ellipsis whitespace-nowrap [&>code]:overflow-hidden [&>code]:text-ellipsis">
            {r.label}
          </span>
          <span className="h-1.5 overflow-hidden rounded-full bg-raised" aria-hidden="true">
            <span
              className="block h-full rounded-full bg-(--tone)"
              style={{ width: `${String(Math.max(2, (r.count / top) * 100))}%` }}
            />
          </span>
          <span className="text-right text-ui tabular-nums whitespace-nowrap text-subdued">
            {num(r.count)}
            {total > 0 && (
              <small className="ml-1.5 text-muted-foreground">
                {((r.count / total) * 100).toFixed(0)}%
              </small>
            )}
          </span>
        </div>
      ))}
      {rows.length > FIRST && (
        <Button
          type="button"
          variant="ghost"
          size="sm"
          className="-ml-2.5 w-fit"
          onClick={() => {
            setAll(!all)
          }}
        >
          {all ? 'Show fewer' : `Show all ${String(rows.length)}`}
        </Button>
      )}
    </div>
  )
}

/** Rows a list shows before it is asked for the rest. */
const FIRST = 8
