import { Link, useRouter } from '@tanstack/react-router'
import { useState } from 'react'
import type { Detection } from '../../lib/build-detect'
import {
  type BuildSummary,
  buildDurationMs,
  detectionParts,
  isOpenBuild,
  sha7,
} from '../../lib/build-display'
import type { BuildState } from '../../lib/builds'
import { cn } from '../../lib/cn'
import { ms } from '../../lib/format'
import { buildNowFn } from '../../server/builds'
import { Ago } from '../ago'
import { Segmented } from '../controls'
import { useNow } from '../poll'
import {
  CELL_MONO,
  CELL_NAME,
  CELL_QUIET,
  CELL_SUB,
  TABLE,
  TABLE_EMPTY,
  TABLE_HEAD,
  TABLE_LINK,
  TABLE_ROW,
  TABLE_ROW_LINK,
  TableMore,
} from '../table'
import { Button } from '../ui/button'
import { useAction } from '../use-action'
import { Chip, Dot } from '../viz'
import { askedBy, buildDot, buildSays } from './build-words'
import { CommitTitle } from './commit-title'

/** What changed · how it went · commit · who asked · took · when. */
const GRID = cn(
  'grid items-center gap-x-6',
  'grid-cols-[minmax(0,1fr)_5.5rem_5rem_7rem_4rem_6rem]',
  '@max-[56rem]/table:grid-cols-[minmax(0,1fr)_5.5rem_6rem]',
  '@max-[34rem]/table:grid-cols-[minmax(0,1fr)_5.5rem]',
)
const WIDE = '@max-[56rem]/table:hidden'
const MID = '@max-[34rem]/table:hidden'
/** One line, and two where the row is narrow. */
const TWO_LINES = cn(
  'block @max-[34rem]/table:line-clamp-2 @max-[34rem]/table:whitespace-normal',
  '@max-[34rem]/table:[overflow-wrap:anywhere]',
)
const FOLDED = 10

/** What an app was built from, the newest first. A row opens its build. */
export function BuildsTable({
  app,
  builds,
  live,
}: {
  app: string
  builds: readonly BuildSummary[]
  live: BuildSummary | undefined
}) {
  const [all, setAll] = useState(false)
  const [only, setOnly] = useState<'all' | 'failed'>('all')
  const now = useNow(builds.some((b) => isOpenBuild(b.state)))
  const failed = builds.filter((b) => b.state === 'failed')
  const shown = only === 'failed' ? failed : builds
  if (builds.length === 0)
    return (
      <ul className={TABLE} aria-label="Builds">
        <li className={TABLE_EMPTY}>Nothing was built yet. The next push is.</li>
      </ul>
    )
  return (
    <>
      {failed.length > 0 && (
        <Segmented
          className="mb-3 first:-mt-5"
          value={only}
          onChange={setOnly}
          label="Which builds"
          options={[
            { value: 'all', label: 'All', count: builds.length },
            { value: 'failed', label: 'Failed', count: failed.length },
          ]}
        />
      )}
      <ul className={TABLE} aria-label="Builds">
        <li className={cn(GRID, TABLE_HEAD)}>
          <span>Change</span>
          <span />
          <span className={WIDE}>Commit</span>
          <span className={WIDE}>Asked by</span>
          <span className={cn('text-right', WIDE)}>Took</span>
          <span className={cn('text-right', MID)}>When</span>
        </li>
        {(all ? shown : shown.slice(0, FOLDED)).map((b) => {
          const open = isOpenBuild(b.state)
          const took = open && now === null ? null : buildDurationMs(b, now ?? 0)
          const news = b.state === 'failed' ? b.error : open ? b.phase : null
          return (
            <li key={b.id} className={cn(GRID, TABLE_ROW, TABLE_ROW_LINK)}>
              <span className="min-w-0">
                <Link
                  to="/apps/$name/builds/$id"
                  params={{ name: app, id: b.id }}
                  className={cn(TABLE_LINK, CELL_NAME, TWO_LINES)}
                >
                  <CommitTitle app={app} sha={b.sha} />
                </Link>
                {news !== null && news !== '' && (
                  <span className={cn(CELL_SUB, TWO_LINES)}>{news}</span>
                )}
                <span className={cn(CELL_SUB, 'hidden @max-[34rem]/table:block')}>
                  <Ago at={b.createdAt} />
                </span>
              </span>
              <span className="inline-flex items-center gap-2 text-ui">
                {b === live ? (
                  <>
                    <Dot state="ok" /> Live
                  </>
                ) : b.state === 'succeeded' ? (
                  <span className="text-muted-foreground">
                    {b.publish === 'candidate' ? 'Tried' : 'Built'}
                  </span>
                ) : (
                  <>
                    <Dot state={buildDot(b.state)} /> {buildSays(b.state)}
                  </>
                )}
              </span>
              <span className={cn(CELL_MONO, WIDE)}>{sha7(b.sha)}</span>
              <span className={cn(CELL_QUIET, 'truncate', WIDE)}>{askedBy(b)}</span>
              <span className={cn(CELL_QUIET, 'text-right', WIDE)}>
                {took === null ? '' : ms(took)}
              </span>
              <span className={cn(CELL_QUIET, 'text-right', MID)}>
                <Ago at={b.createdAt} />
              </span>
            </li>
          )
        })}
        {shown.length > FOLDED && (
          <TableMore
            open={all}
            onToggle={() => setAll(!all)}
            more={`Show all ${String(shown.length)}`}
            less="Show the newest only"
          />
        )}
      </ul>
    </>
  )
}

/** Builds the newest code, then opens that build. */
export function BuildNowButton({
  app,
  label = 'Build now',
  disabled,
  reason,
}: {
  app: string
  label?: string
  disabled?: boolean
  reason?: string
}) {
  const router = useRouter()
  const { run: act, busy, error } = useAction()
  const run = () => {
    act(() => buildNowFn({ data: { app } }), {
      invalidate: false,
      onDone: (r) =>
        router.navigate({ to: '/apps/$name/builds/$id', params: { name: app, id: r.value.id } }),
    })
  }
  return (
    <span className="inline-flex flex-wrap items-center justify-end gap-2.5 text-note">
      {error !== null && (
        <span role="alert" className="max-w-[28rem] text-right text-danger-ink">
          {error}
        </span>
      )}
      <Button
        type="button"
        variant="outline"
        disabled={busy || disabled === true}
        title={reason}
        onClick={run}
      >
        {busy ? 'Starting…' : label}
      </Button>
    </span>
  )
}

type OverviewBuild = {
  summary: BuildSummary
  detection: Detection | null
  warningCount: number
}

/** "Railpack, Node 24.18.1 (.tool-versions), pnpm 11.18.0, TanStack Start". */
export function DetectionLine({ app, build }: { app: string; build: OverviewBuild }) {
  return (
    <ul className="m-0 flex list-none flex-wrap gap-x-5 gap-y-1 p-0 text-muted-foreground">
      {detectionParts(build.summary.resolvedStrategy, build.detection).map((p) => (
        <li key={p.text} className="min-w-0 [overflow-wrap:anywhere]">
          {p.code === true ? (
            <>
              Starts with <code>{p.text}</code>
            </>
          ) : (
            p.text
          )}
        </li>
      ))}
      {build.warningCount > 0 && (
        <li>
          <Link to="/apps/$name/builds/$id" params={{ name: app, id: build.summary.id }}>
            <Chip tone="warn">
              {build.warningCount} {build.warningCount === 1 ? 'warning' : 'warnings'}
            </Chip>
          </Link>
        </li>
      )}
    </ul>
  )
}

/* For the pages of what builds them all (Server, Builds). */
export const BuildStateChip = ({ state }: { state: BuildState }) => (
  <span className="inline-flex items-center gap-2 text-ui">
    <Dot state={buildDot(state)} /> {buildSays(state)}
  </span>
)
export const requesterLabel = askedBy
