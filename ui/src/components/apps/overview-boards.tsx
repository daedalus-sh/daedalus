import { useRouter } from '@tanstack/react-router'
import { RotateCwIcon } from 'lucide-react'
import { DASH } from '../../lib/format'
import { triggerDeploy } from '../../server/registry'
import { Ago } from '../ago'
import { useRootAction } from '../root-action'
import { EMPTY } from '../tokens'
import { Button } from '../ui/button'
import { Board, Facts } from '../viz'
import { CloneButton } from '../workspace'
import type { LoaderData } from './shared'

type Frame = NonNullable<LoaderData>

/** The quiet value face: what every healthy row reads as. */
const QUIET = 'text-muted-foreground'

/** Where what runs comes from, and how it gets here. */
export function FromBoard({ frame }: { frame: Frame }) {
  const { app, lastDeploy, pullBroken, deployShot } = frame
  return (
    <Board title="Where it comes from" span={6} aside={<RedeployButton name={app.name} />}>
      <Facts
        list
        rows={[
          {
            k: 'Image',
            v: <code title={app.effectiveImage}>{app.effectiveImage}</code>,
          },
          { k: 'Container', v: <code>app-{app.name}</code> },
          {
            k: 'New versions',
            v: app.deployEnable ? 'By themselves, after each build' : 'Held back',
          },
          ...(lastDeploy === null
            ? []
            : [
                {
                  k: 'Runs',
                  v: (
                    <code title={lastDeploy.digest}>
                      {lastDeploy.digest.replace('sha256:', '').slice(0, 12)}
                    </code>
                  ),
                },
                {
                  k: 'The last time it was put live',
                  v:
                    lastDeploy.result === 'ok' ? (
                      <span className={QUIET}>Went well</span>
                    ) : (
                      <span className="font-semibold text-danger-ink">{lastDeploy.result}</span>
                    ),
                },
              ]),
          ...(deployShot === null
            ? []
            : [
                {
                  k: 'Its page after that',
                  v: (
                    <span className={deployShot.ok ? QUIET : 'font-semibold text-danger-ink'}>
                      {deployShot.ok ? 'Opened well' : 'Showed an error'}
                      {deployShot.at !== null && (
                        <>
                          , <Ago at={deployShot.at} />
                        </>
                      )}
                    </span>
                  ),
                },
              ]),
          ...(pullBroken
            ? [
                {
                  k: 'Fetching',
                  v: (
                    <span className="font-semibold text-danger-ink">Fails: look at the images</span>
                  ),
                },
              ]
            : []),
        ]}
      />
    </Board>
  )
}

/**
 * The clone of this app's repo under ~/projects on the host, where a Claude
 * Code session works on it directly from this box. The host keeps it current
 * — a deploy landing pulls it, a 30-minute timer backstops — so the button is
 * only ever "make it exist" or "don't wait for the timer".
 */
export function WorkspaceBoard({
  repo,
  workspace,
  workspaceRoot,
}: {
  repo: Frame['repo']
  workspace: Frame['workspace']
  workspaceRoot: Frame['workspaceRoot']
}) {
  return (
    <Board
      title="The copy on the home computer"
      span={6}
      aside={<CloneButton repo={repo} cloned={workspace !== null} />}
    >
      {workspace ? (
        <Facts
          list
          rows={[
            {
              k: 'Code',
              v: (
                <a
                  href={`https://github.com/${repo}`}
                  target="_blank"
                  rel="noreferrer"
                  className="text-foreground hover:text-foreground"
                >
                  {repo}
                </a>
              ),
            },
            {
              k: 'Folder',
              v: (
                <code className="[overflow-wrap:anywhere]">{`${workspaceRoot}/${workspace.name}`}</code>
              ),
            },
            {
              k: 'At',
              v: (
                <code className="[overflow-wrap:anywhere]">
                  {workspace.branch ?? DASH} @ {workspace.head ?? DASH}
                </code>
              ),
            },
            {
              k: 'Changes not saved',
              v: workspace.dirty ? (
                <span className="text-warning-ink font-semibold">Yes</span>
              ) : (
                <span className={QUIET}>None</span>
              ),
            },
            {
              k: 'Same as GitHub',
              v:
                workspace.ahead === null || workspace.behind === null ? (
                  DASH
                ) : workspace.ahead === 0 && workspace.behind === 0 ? (
                  <span className={QUIET}>Yes</span>
                ) : (
                  [
                    workspace.ahead > 0 ? `${String(workspace.ahead)} ahead` : null,
                    workspace.behind > 0 ? `${String(workspace.behind)} behind` : null,
                  ]
                    .filter(Boolean)
                    .join(' · ')
                ),
            },
            {
              k: 'Last looked',
              v: workspace.sync ? (
                <span
                  className={
                    workspace.sync.result === 'failed' ? 'text-danger-ink font-semibold' : QUIET
                  }
                  title={workspace.sync.detail || undefined}
                >
                  {workspace.sync.result === 'ok'
                    ? 'Went well'
                    : workspace.sync.result === 'failed'
                      ? 'Failed'
                      : workspace.sync.result}
                  , <Ago at={workspace.sync.at} />
                </span>
              ) : (
                'Not yet'
              ),
            },
          ]}
        />
      ) : (
        <p className={EMPTY}>
          Not here yet.{' '}
          <a href={`https://github.com/${repo}`} target="_blank" rel="noreferrer">
            {repo}
          </a>{' '}
          would go to <code>{workspaceRoot}</code> and stay the same as GitHub by itself.
        </p>
      )}
    </Board>
  )
}

/**
 * Looks for a newer version now, not in two minutes. One that is already live stays as it is, so this
 * is no restart.
 */
function RedeployButton({ name }: { name: string }) {
  const router = useRouter()
  const { running, answer, start } = useRootAction({
    onSettle: () => {
      void router.invalidate()
    },
  })

  return (
    <span className="inline-flex items-center gap-2.5 text-note">
      {answer !== null && (
        <span
          role={answer.outcome === 'done' ? 'status' : 'alert'}
          className={answer.outcome === 'done' ? 'text-muted-foreground' : 'text-danger-ink'}
        >
          {answer.outcome === 'done' ? 'Looked just now' : answer.detail || 'It did not work.'}
        </span>
      )}
      <Button
        type="button"
        variant="outline"
        size="sm"
        disabled={running}
        onClick={() => {
          start(() => triggerDeploy({ data: name }))
        }}
      >
        <RotateCwIcon aria-hidden="true" className={running ? 'animate-spin' : undefined} />
        {running ? 'Looking' : 'Look for a new version'}
      </Button>
    </span>
  )
}
