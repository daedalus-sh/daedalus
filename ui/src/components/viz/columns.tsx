// Columns: a series in buckets, what failed drawn as the foot of the same column.
import { cn } from '../../lib/cn'
import { num } from '../../lib/format'
import type { Tone } from '../../lib/tone'
import { EMPTY } from '../tokens'

export type Column = {
  label: string
  value: number
  /** The tip's reading. Without one it is the value, and the failures when there are any. */
  display?: string
  /** How much of `value` failed. At the foot, so failures compare on one base line. */
  failed?: number
}

function columnText(p: Column, failed: number): string {
  if (p.display !== undefined) return p.display
  return failed > 0 ? `${num(p.value)}, ${num(failed)} failed` : num(p.value)
}

const FILL: Partial<Record<Tone, string>> = { warn: 'var(--warning)', bad: 'var(--danger)' }

/** 96 high; 120 for a page's main chart, 72 beside another. */
export function Columns({
  points,
  tone,
  height = 96,
  empty = 'Nothing yet',
}: {
  points: Column[]
  tone?: Tone
  height?: number
  empty?: string
}) {
  if (points.length === 0) return <p className={EMPTY}>{empty}</p>
  const max = Math.max(...points.map((p) => p.value), 0.0001)
  const fill = (tone !== undefined && FILL[tone]) || 'var(--chart-1)'
  return (
    <div className="flex w-full select-none items-end border-input border-b" style={{ height }}>
      {points.map((p, i) => {
        const failed = Math.min(Math.max(p.failed ?? 0, 0), p.value)
        return (
          <div
            key={`${p.label}-${String(i)}`}
            data-tip-now=""
            className={cn(
              'group flex h-full min-w-0 flex-1 items-end rounded-t-[3px] px-px hover:bg-foreground/[0.05]',
              // A few columns stay slim; a month of them fills the line.
              points.length < 24 && 'max-w-[1.625rem]',
            )}
            title={`${p.label}: ${columnText(p, failed)}`}
          >
            <span
              className="flex w-full flex-col justify-end overflow-hidden rounded-t-[3px]"
              style={{
                // An empty bucket is a gap; a small one is still seen.
                height: p.value === 0 ? 0 : `max(2px, ${String((p.value / max) * 100)}%)`,
              }}
            >
              {failed < p.value && (
                <span className="block min-h-0 flex-1" style={{ background: fill }} />
              )}
              {failed > 0 && (
                <span
                  className="block min-h-[2px] flex-none bg-danger"
                  style={{ height: `${String((failed / p.value) * 100)}%` }}
                />
              )}
            </span>
          </div>
        )
      })}
    </div>
  )
}
