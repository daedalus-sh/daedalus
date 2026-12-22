import { useState } from 'react'
import { Ago } from '../../../components/ago'
import { usePoll } from '../../../components/poll'
import { PictureSkeleton } from '../../../components/skeleton'
import { Board, Pulse } from '../../../components/viz'
import type { LeagueMachine } from '../../../core/league/read'
import { fetchLeagueScreenFn } from '../../../server/league'

// The picture of the game, every five seconds while a game runs
// (agent/src/node/league/screen/): a stream at a fraction of the cost. The
// page learns a picture exists (and its size) from the live read, so the
// board takes its place and shape at once, a skeleton until the picture
// itself lands; then it asks every two seconds and swaps the picture only
// when it is a new one. It steps aside once the newest picture is more than
// a minute old — no game, or no agent taking them.

/** How old a picture may be and still be shown. */
const FRESH_MS = 60_000

type Shot = { at: string; width: number; height: number; src: string }

export function ScreenBoard({
  m,
  game = 'game',
  alt = 'The League of Legends game window',
}: {
  m: Pick<LeagueMachine, 'id' | 'screen'>
  /** Whose picture: League's, or an integration's by its id. */
  game?: string
  alt?: string
}) {
  const [shot, setShot] = useState<Shot | null>(null)
  const meta = m.screen
  const wanted = meta !== null && Date.now() - Date.parse(meta.at) < FRESH_MS
  usePoll(
    async () => {
      if (!wanted) return
      const next = await fetchLeagueScreenFn({
        data: { node: m.id, since: shot?.at ?? null, game },
      })
      if (next !== null) setShot(next)
    },
    2000,
    true,
  )
  if (!wanted) return null
  const size = shot ?? meta
  return (
    <Board
      title="Your screen"
      span={12}
      aside={
        <span className="inline-flex items-center gap-1.5">
          <Pulse on tone="bad" />
          <span>
            {String(size.width)} × {String(size.height)}
            {shot !== null && (
              <>
                {' · '}
                <Ago at={shot.at} />
              </>
            )}
          </span>
        </span>
      }
    >
      {shot === null ? (
        <PictureSkeleton ratio={size.width / size.height} />
      ) : (
        <img
          className="block h-auto w-full rounded-lg bg-black ring-1 ring-hairline"
          src={shot.src}
          alt={alt}
          width={shot.width}
          height={shot.height}
          style={{ aspectRatio: `${String(shot.width)} / ${String(shot.height)}` }}
        />
      )}
    </Board>
  )
}
