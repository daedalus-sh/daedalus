import { useEffect, useRef, useState } from 'react'
import { cn } from '../../lib/cn'
import { BOX, EMPTY, INPUT_FORM, SEGMENT_ITEM, SEGMENT_ITEM_ON, SEGMENT_TRACK } from '../tokens'
import { Button } from '../ui/button'
import { Input } from '../ui/input'
import type { Line } from './use-computer'

const RANK: Record<string, number> = { error: 0, warn: 1, info: 2 }
const LEVELS = [
  ['All', 9],
  ['Info', 2],
  ['Warnings', 1],
  ['Errors', 0],
] as const
const FROM = [
  ['Both', null],
  ['Daedalus', 'service'],
  ['App', 'app'],
] as const

/** What the service and the app wrote since the page opened, newest at the foot. */
export function LogTab({ lines }: { lines: Line[] }) {
  const [most, setMost] = useState(2)
  const [find, setFind] = useState('')
  const foot = useRef<HTMLDivElement>(null)
  const follow = useRef(true)
  const [from, setFrom] = useState<Line['from'] | null>(null)
  const [held, setHeld] = useState<Line[] | null>(null)
  const word = find.trim().toLowerCase()
  const shown = (held ?? lines)
    .filter((l) => from === null || l.from === from)
    .filter((l) => (RANK[l.level] ?? 3) <= most && l.text.toLowerCase().includes(word))
    .slice(-500)
  const last = shown.at(-1)
  useEffect(() => {
    if (last !== undefined && follow.current) foot.current?.scrollTo(0, foot.current.scrollHeight)
  }, [last])
  return (
    <>
      <div className="mb-3 flex flex-wrap items-center gap-3" data-place="device/log">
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
        <div className={SEGMENT_TRACK}>
          {FROM.map(([label, id]) => (
            <button
              key={label}
              type="button"
              aria-pressed={from === id}
              className={cn(SEGMENT_ITEM, from === id && SEGMENT_ITEM_ON)}
              onClick={() => setFrom(id)}
            >
              {label}
            </button>
          ))}
        </div>
        <Input
          aria-label="Find in the log"
          placeholder="Find"
          value={find}
          className={cn(INPUT_FORM, 'min-w-40 max-w-[16rem] flex-1')}
          onChange={(e) => setFind(e.target.value)}
        />
        <Button
          size="sm"
          variant="outline"
          aria-pressed={held !== null}
          onClick={() => setHeld(held === null ? lines : null)}
        >
          {held === null ? 'Pause' : 'Continue'}
        </Button>
      </div>
      <div
        ref={foot}
        className={cn(BOX, 'h-[65vh] overflow-auto px-4 py-3 font-mono text-note')}
        onScroll={(e) => {
          const el = e.currentTarget
          follow.current = el.scrollHeight - el.scrollTop - el.clientHeight < 24
        }}
      >
        {shown.length === 0 && <p className={EMPTY}>Nothing to show.</p>}
        {shown.map((l) => (
          <p key={`${l.from}${String(l.seq)}${l.at}`} className="m-0 flex gap-3">
            <span className="flex-none text-muted-foreground">
              {new Date(l.at).toLocaleTimeString('en-GB')}
            </span>
            <span
              className={cn(
                'w-10 flex-none',
                l.level === 'error'
                  ? 'text-danger-ink'
                  : l.level === 'warn'
                    ? 'text-warning-ink'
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
