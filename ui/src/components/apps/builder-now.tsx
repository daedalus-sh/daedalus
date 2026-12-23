// What is being built now, step by step, live.

import { useRouter } from '@tanstack/react-router'
import {
  buildDurationMs,
  buildTimeline,
  type LiveBuild,
  sha7,
  type TimelineStep,
} from '../../lib/build-display'
import { cn } from '../../lib/cn'
import { ms } from '../../lib/format'
import { fetchBuilderNow } from '../../server/builds'
import { Ago } from '../ago'
import { AppIcon } from '../controls'
import { useLiveValue, useNow } from '../poll'
import { Dot } from '../viz'
import { requesterLabel } from './builds'

const DOT: Record<TimelineStep['status'], 'ok' | 'run' | 'bad' | 'off'> = {
  done: 'ok',
  running: 'run',
  failed: 'bad',
  pending: 'off',
  skipped: 'off',
}
const STEP: Record<string, string> = {
  cloning: 'Fetch',
  detecting: 'Look',
  checking: 'Check',
  building: 'Build',
  publishing: 'Store',
}
export const stepName = (s: string): string => STEP[s] ?? s.charAt(0).toUpperCase() + s.slice(1)

export const isBuilding = (b: LiveBuild): boolean => b.state !== 'queued'

/** Read again every 3 s while something is built, every 15 s to see a new one. */
export function useBuilding(initial: LiveBuild[]): LiveBuild[] {
  const router = useRouter()
  return useLiveValue(
    initial,
    async (current) => {
      const next = await fetchBuilderNow()
      // One finished: the counts below are now one build out of date.
      if (current.some((b) => !next.some((n) => n.id === b.id))) void router.invalidate()
      return next
    },
    (current) => (current.length > 0 ? 3000 : 15_000),
    () => true,
  )
}

export function NowBuilding({ builds }: { builds: LiveBuild[] }) {
  const router = useRouter()
  const now = useNow(builds.length > 0)
  if (builds.length === 0) return null
  return (
    <ul className="m-0 mb-11 flex list-none flex-col gap-2 p-0" aria-label="Being built now">
      {builds.map((b) => {
        const took = now === null ? null : buildDurationMs(b, now)
        return (
          <li key={b.id}>
            <button
              type="button"
              onClick={() =>
                void router.navigate({
                  to: '/apps/$name/builds/$id',
                  params: { name: b.app, id: b.id },
                })
              }
              className="flex w-full cursor-pointer items-center gap-3.5 rounded-[14px] border-0 bg-raised px-5 py-4 text-left text-foreground hover:bg-lifted max-rail:flex-wrap"
            >
              <AppIcon name={b.app} hasIcon size={40} />
              <span className="min-w-0 flex-1">
                <span className="block font-semibold text-body">{b.app}</span>
                <span className="block text-muted-foreground text-ui tabular-nums">
                  {isBuilding(b) ? (
                    `Building for ${ms(took)}`
                  ) : (
                    <>
                      Waits its turn, asked <Ago at={b.createdAt} />
                    </>
                  )}
                  {`, ${requesterLabel(b)}, ${sha7(b.sha)}`}
                  {b.publish === 'candidate' && ', only to try it'}
                </span>
              </span>
              <span className="flex flex-wrap items-center gap-x-4 gap-y-1 max-rail:w-full">
                {buildTimeline(b.state, b.timings).map((s) => (
                  <span
                    key={s.phase}
                    className={cn(
                      'inline-flex items-center gap-1.5 text-ui tabular-nums',
                      s.status === 'pending' && 'text-muted-foreground',
                    )}
                  >
                    <Dot state={DOT[s.status]} />
                    {stepName(s.phase)}
                    {s.ms !== null && (
                      <span className="text-muted-foreground text-note">{ms(s.ms)}</span>
                    )}
                  </span>
                ))}
              </span>
            </button>
          </li>
        )
      })}
    </ul>
  )
}
