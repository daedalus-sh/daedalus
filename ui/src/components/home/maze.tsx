import { useEffect, useState } from 'react'
import type { Status } from '../../host/controller/generated'
import { cn } from '../../lib/cn'

// The Daedalus line: one thread to the centre, cut where something stopped.

export type MazeState = 'ok' | 'warn' | 'bad' | 'away'
export const mazeOf = (status: Status): MazeState =>
  status === 'down' ? 'bad' : status === 'attention' ? 'warn' : 'ok'

const DOT: Record<MazeState, string> = {
  ok: 'var(--success)',
  warn: 'var(--warning)',
  bad: 'var(--danger)',
  away: 'var(--off)',
}
let drawn: MazeState | null = null

/** It draws itself once, when how things are changes. */
export function Maze({ state }: { state: MazeState }) {
  const [draw] = useState(drawn !== state)
  useEffect(() => {
    drawn = state
  }, [state])
  const line = draw
    ? '[stroke-dasharray:1] animate-[maze-draw_1.3s_cubic-bezier(0.5,0,0.2,1)] motion-reduce:animate-none'
    : ''
  const whole = state === 'ok' || state === 'warn'
  return (
    <svg
      viewBox="3 3 26 26"
      fill="none"
      strokeWidth="1.15"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      data-maze={state}
      className="size-[78px] flex-none overflow-visible max-rail:size-10"
    >
      {whole ? (
        <path
          pathLength="1"
          stroke="currentColor"
          className={line}
          d="M4 28V4H28V28H8V8H24V24H12V12H20V20H16V16"
        />
      ) : (
        <>
          <path pathLength="1" stroke="currentColor" className={line} d="M4 28V4H28V13" />
          <path
            pathLength="1"
            stroke="var(--off)"
            className={cn(line)}
            d="M28 19V28H8V8H24V24H12V12H20V20H16V16"
          />
        </>
      )}
      <circle cx={whole ? 16 : 28} cy="16" r="1.9" fill={DOT[state]} />
    </svg>
  )
}
