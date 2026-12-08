import { useState } from 'react'
import { Ago } from '../../../components/ago'
import { usePoll } from '../../../components/poll'
import { Board, Pulse } from '../../../components/viz'
import type { LeagueMachine } from '../../../core/league/read'
import { fetchLeagueScreenFn } from '../../../server/league'

// The picture of the game, every five seconds while a game runs
// (agent/src/node/league/screen/): a stream at a fraction of the cost. The
// page asks every two seconds and moves the picture only when it is a new
// one; it shows it at the window's own shape, and steps aside once the
// newest picture is more than a minute old — no game, or no agent taking
// them.

/** How old a picture may be and still be shown. */
const FRESH_MS = 60_000

type Shot = { at: string; width: number; height: number; src: string }

export function ScreenBoard({ m }: { m: LeagueMachine }) {
  const [shot, setShot] = useState<Shot | null>(null)
  const fresh = (at: string | undefined) =>
    at !== undefined && Date.now() - Date.parse(at) < FRESH_MS
  const wanted = fresh(m.screen?.at)
  usePoll(
    async () => {
      if (!wanted) return
      const next = await fetchLeagueScreenFn({ data: { node: m.id, since: shot?.at ?? null } })
      if (next !== null) setShot(next)
    },
    2000,
    true,
  )
  if (!wanted || shot === null || !fresh(shot.at)) return null
  return (
    <Board
      title="Your screen"
      span={12}
      aside={
        <span className="inline-flex items-center gap-1.5">
          <Pulse on tone="bad" />
          <span>
            {String(shot.width)} × {String(shot.height)} · <Ago at={shot.at} />
          </span>
        </span>
      }
    >
      <img
        className="block h-auto w-full rounded-lg bg-black ring-1 ring-hairline"
        src={shot.src}
        alt="The League of Legends game window"
        width={shot.width}
        height={shot.height}
        style={{ aspectRatio: `${String(shot.width)} / ${String(shot.height)}` }}
      />
    </Board>
  )
}
