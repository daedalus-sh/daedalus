import { useEffect, useRef, useState } from 'react'
import { cn } from '../../lib/cn'
import { EMPTY, INPUT_FORM, SEGMENT_ITEM, SEGMENT_ITEM_ON, SEGMENT_TRACK } from '../tokens'
import { Input } from '../ui/input'
import { GLASS } from '../viz'
import type { Line } from './use-computer'

const RANK: Record<string, number> = { error: 0, warn: 1, info: 2 }
const LEVELS = [
  ['All', 9],
  ['Info', 2],
  ['Warnings', 1],
  ['Errors', 0],
] as const

/** What the service and the app wrote since the page opened, newest at the foot. */
export function LogTab({ lines }: { lines: Line[] }) {
  const [most, setMost] = useState(2)
  const [find, setFind] = useState('')
  const foot = useRef<HTMLDivElement>(null)
  const follow = useRef(true)
  const word = find.trim().toLowerCase()
  const shown = lines
    .filter((l) => (RANK[l.level] ?? 3) <= most && l.text.toLowerCase().includes(word))
    .slice(-500)
  const last = shown.at(-1)
  useEffect(() => {
    if (last !== undefined && follow.current) foot.current?.scrollTo(0, foot.current.scrollHeight)
  }, [last])
  return (
    <>
      <div className="mb-3 flex flex-wrap items-center gap-3">
        <div className={SEGMENT_TRACK}>
          {LEVELS.map(([label, rank]) => (
            <button
              key={label}
              type="button"
              aria-pressed={most === rank}
              className={cn(SEGMENT_ITEM, most === rank && SEGMENT_ITEM_ON)}
              onClick={() => setMost(rank)}
            >
              {label}
            </button>
          ))}
        </div>
        <Input
          aria-label="Find in the log"
          placeholder="Find"
          value={find}
          className={cn(INPUT_FORM, 'max-w-[16rem]')}
          onChange={(e) => setFind(e.target.value)}
        />
      </div>
      <div
        ref={foot}
        className={cn(GLASS, 'h-[65vh] overflow-auto px-4 py-3 font-mono text-[0.75rem]')}
        onScroll={(e) => {
          const el = e.currentTarget
          follow.current = el.scrollHeight - el.scrollTop - el.clientHeight < 24
        }}
      >
        {shown.length === 0 && <p className={EMPTY}>Nothing to show.</p>}
        {shown.map((l) => (
          <p key={`${l.from}${String(l.seq)}${l.at}`} className="m-0 flex gap-3 leading-[1.7]">
            <span className="flex-none text-muted-foreground">
              {new Date(l.at).toLocaleTimeString('en-GB')}
            </span>
            <span
              className={cn(
                'w-10 flex-none',
                l.level === 'error'
                  ? 'text-danger'
                  : l.level === 'warn'
                    ? 'text-warning'
                    : 'text-muted-foreground',
              )}
            >
              {l.level}
            </span>
            <span className="min-w-0 [overflow-wrap:anywhere]">
              {l.from === 'app' && <span className="text-muted-foreground">app: </span>}
              {l.text}
            </span>
          </p>
        ))}
      </div>
    </>
  )
}
