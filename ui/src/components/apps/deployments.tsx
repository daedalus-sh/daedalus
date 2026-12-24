import { Link } from '@tanstack/react-router'
import { rollUp } from '../../lib/activity-lines'
import type { AppPatch } from '../../lib/apps/replies'
import type { AppTabData } from '../../lib/operation-types'
import { EMPTY } from '../tokens'
import { BoardGrid, Section } from '../viz'
import { liveBuild, useBuilds } from './build-words'
import { BuildsTable } from './builds'
import { FromBoard, WorkspaceBoard } from './overview-boards'
import { PutLive } from './put-live'
import type { LoaderData } from './shared'

type Data = Extract<AppTabData, { kind: 'deployments' }>

/** What changed in an app: its builds, what went live, the copy of its code here, and the log of it all. */
export function Deployments({
  frame,
  td,
  patch,
}: {
  frame: NonNullable<LoaderData>
  td: Data
  patch: (p: AppPatch) => void
}) {
  const { app } = frame
  const read = useBuilds(app.name).value
  const builds = read !== null && read.length >= td.builds.length ? read : td.builds
  if (app.sourceMode === 'local')
    return (
      <p className="m-0 text-muted-foreground">
        It runs straight from <code>stacks/{app.name}/app</code>: a change is live when the file is
        saved, so there is nothing to build.
      </p>
    )
  const current = td.deployments.find((d) => d.isCurrent)
  return (
    <div className="flex flex-col gap-11">
      <div>
        {!app.buildOnBox && (
          <p className="mt-0 mb-4 text-muted-foreground">
            This server does not build it.{' '}
            <Link to="/apps/$name" params={{ name: app.name }} search={{ tab: 'settings' }}>
              Change that in its settings
            </Link>
          </p>
        )}
        {app.buildOnBox && app.githubRepoId === null && (
          <p className="mt-0 mb-4 text-muted-foreground">
            Not linked to its code on GitHub yet. Build now links it, and so does the next push.
          </p>
        )}
        <BuildsTable
          app={app.name}
          builds={builds}
          live={liveBuild(builds, current?.revision ?? null)}
        />
      </div>
      <PutLive app={app} deploys={td.deployments} patch={patch} />
      <BoardGrid>
        <FromBoard frame={frame} />
        <WorkspaceBoard
          repo={frame.repo}
          workspace={frame.workspace}
          workspaceRoot={frame.workspaceRoot}
        />
      </BoardGrid>
      <Activity td={td} />
    </div>
  )
}

/** A whole digest is ten lines on a phone: its first 12 name it, and the title has the rest. */
const short = (line: string) =>
  line.replace(/(sha256:)?([0-9a-f]{64})/g, (_m, _p: string | undefined, h: string) =>
    h.slice(0, 12),
  )

/** What the server wrote while it looked for a new version and put it live. */
function Activity({ td }: { td: Data }) {
  if (td.logState === 'unavailable' || td.logState === 'disabled')
    return (
      <Section title="The last 6 hours">
        <p className="m-0 text-muted-foreground">Its log could not be read now.</p>
      </Section>
    )
  const lines = rollUp(td.activity)
  return (
    <Section
      title="The last 6 hours"
      note="What the server wrote while it looked for a new version. It looks every two minutes; the same line again is counted."
    >
      {lines.length === 0 ? (
        <p className={EMPTY}>Nothing.</p>
      ) : (
        <div className="max-h-80 overflow-auto overscroll-contain rounded-xl bg-raised py-1.5 font-mono text-note">
          {lines.map((l) => (
            <div
              key={l.key}
              className="grid grid-cols-[7.25rem_minmax(0,1fr)_auto] items-baseline gap-3 px-3.5 py-1"
            >
              <time className="whitespace-nowrap text-muted-foreground" dateTime={l.ts}>
                {l.at.replace(/\.\d+$/, '')}
              </time>
              <span className="min-w-0 [overflow-wrap:anywhere]" title={l.line}>
                {short(l.line)}
              </span>
              {l.count > 1 && (
                <span
                  className="whitespace-nowrap text-muted-foreground tabular-nums"
                  title={`${String(l.count)} times, the last at ${l.lastAt}`}
                >
                  ×{l.count}
                </span>
              )}
            </div>
          ))}
        </div>
      )}
    </Section>
  )
}
