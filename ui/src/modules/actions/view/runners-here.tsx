import { useCut } from '../../../components/cut'
import {
  CELL_QUIET,
  TABLE,
  TABLE_EMPTY,
  TABLE_HEAD,
  TABLE_LINK,
  TABLE_ROW,
  TABLE_ROW_LINK,
} from '../../../components/table'
import { Dot, Section } from '../../../components/viz'
import { cn } from '../../../lib/cn'
import { bytes, duration, num, since } from '../../../lib/format'
import { ending, endingWord } from '../data/parse'
import type { RunnersHere } from '../data/runners'

// The jobs your own computers took, and the ones that wait for one.

const project = (repo: string): string => repo.split('/').at(-1) ?? repo

export function Waiting({ here }: { here: RunnersHere }) {
  if (here.queue.length === 0) return null
  return (
    <Section title="Waiting" aside={num(here.queue.length)}>
      <ul className={TABLE} aria-label="Jobs that wait">
        {here.queue.map((j) => (
          <li
            key={j.id}
            className={cn('flex items-center gap-4', TABLE_ROW, j.url !== null && TABLE_ROW_LINK)}
            title={j.labels.join(', ')}
          >
            <span className="min-w-0 flex-1">
              {j.url === null ? (
                <b className="font-semibold">{project(j.repo)}</b>
              ) : (
                <a
                  href={j.url}
                  target="_blank"
                  rel="noreferrer"
                  className={cn(TABLE_LINK, 'font-semibold text-foreground')}
                >
                  {project(j.repo)}
                </a>
              )}
              <span className="text-muted-foreground">
                {`, ${j.workflow === null ? '' : `${j.workflow}, `}${j.name}`}
              </span>
              {j.held !== null && <span className="block text-note">{j.held}</span>}
            </span>
            <span className={cn(CELL_QUIET, 'flex-none')}>{duration(j.waitingSecs)}</span>
          </li>
        ))}
      </ul>
    </Section>
  )
}

const RUN_GRID = cn(
  'grid items-center gap-x-6 @max-[60rem]/table:gap-x-4',
  'grid-cols-[minmax(0,1fr)_minmax(0,1.6fr)_8.5rem_minmax(0,1.8fr)_4rem_5.5rem]',
  '@max-[46rem]/table:grid-cols-[minmax(0,1fr)_auto] @max-[46rem]/table:gap-y-0.5',
)
const WIDE = '@max-[46rem]/table:hidden'

type Run = RunnersHere['runs'][number]

function went(r: Run): { state: 'ok' | 'bad' | 'off' | 'run'; word: string } {
  if (r.state === 'starting') return { state: 'run', word: 'Starts' }
  if (r.state === 'up')
    return { state: 'run', word: r.job === null ? 'Waits for its job' : 'Running' }
  if (r.job?.conclusion != null)
    return {
      state: ending('completed', r.job.conclusion),
      word: endingWord('completed', r.job.conclusion),
    }
  return { state: 'off', word: r.job === null ? 'Got no job' : 'Ended' }
}

const sentence = (s: string): string => s.charAt(0).toUpperCase() + s.slice(1)

/** What it does right now. */
const more = (r: Run): string | null =>
  r.state === 'up'
    ? [
        r.step,
        r.cpuPercent === null ? null : `processor ${num(r.cpuPercent)}%`,
        r.memoryBytes === null ? null : `memory ${bytes(r.memoryBytes)}`,
      ]
        .filter((x) => x !== null)
        .join(', ') || null
    : null

export function DoneHere({ here }: { here: RunnersHere }) {
  const { shown, more: rest } = useCut(here.runs, 8)
  const { month } = here
  return (
    <Section
      title="Done at home"
      aside={`${num(month.jobs)} jobs, ${num(month.minutes)} min in 30 days`}
    >
      <div>
        <ul className={TABLE} aria-label="Jobs done at home">
          <li className={cn(RUN_GRID, TABLE_HEAD, WIDE)}>
            <span>Project</span>
            <span>Job</span>
            <span>How it went</span>
            <span>On</span>
            <span className="text-right">Took</span>
            <span className="text-right">When</span>
          </li>
          {here.runs.length === 0 && <li className={TABLE_EMPTY}>No job came here yet.</li>}
          {shown.map((r) => {
            const w = went(r)
            const also = more(r)
            const url = r.job?.url ?? null
            return (
              <li
                key={r.name}
                className={cn(RUN_GRID, TABLE_ROW, url !== null && TABLE_ROW_LINK)}
                title={r.name}
              >
                {url === null ? (
                  <b className="truncate font-semibold">{project(r.repo)}</b>
                ) : (
                  <a
                    href={url}
                    target="_blank"
                    rel="noreferrer"
                    className={cn(TABLE_LINK, 'truncate font-semibold text-foreground')}
                  >
                    {project(r.repo)}
                  </a>
                )}
                <span className="min-w-0 @max-[46rem]/table:order-3 @max-[46rem]/table:text-muted-foreground">
                  {r.job?.name ?? (
                    <span className="text-muted-foreground">
                      {r.outcome === null ? 'None yet' : sentence(r.outcome)}
                    </span>
                  )}
                  {also !== null && (
                    <span className="block text-muted-foreground text-note">{also}</span>
                  )}
                </span>
                <span className="inline-flex items-center gap-2 @max-[46rem]/table:order-2">
                  <Dot state={w.state} />
                  {w.word}
                </span>
                <span className={cn(CELL_QUIET, WIDE)}>{r.machine}</span>
                <span className={cn(CELL_QUIET, 'text-right', WIDE)}>
                  {duration(r.lasted ?? r.startedAgo)}
                </span>
                <span className={cn(CELL_QUIET, 'text-right @max-[46rem]/table:order-4')}>
                  {since(r.startedAgo)}
                </span>
              </li>
            )
          })}
        </ul>
        {rest}
        {month.longest !== null && (
          <p className="m-0 mt-3 text-muted-foreground text-note">
            {`The longest took ${num(month.longest.minutes)} min: ${month.longest.name.split('/').at(-1)?.replace(' · ', ', ')}.`}
          </p>
        )}
      </div>
    </Section>
  )
}
