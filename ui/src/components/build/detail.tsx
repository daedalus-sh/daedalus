import { type BuildView, isOpenBuild, reportFailureText, sha7 } from '../../lib/build-display'
import { isActiveBuildState } from '../../lib/builds'
import type { BuildPageApp } from '../../lib/operation-types'
import { appRepo } from '../../lib/site'
import { useSite } from '../../lib/site-context'
import { Ago } from '../ago'
import { askedBy, buildDot, buildSays } from '../apps/build-words'
import { BuildNowButton } from '../apps/builds'
import { useCommit } from '../apps/commit-title'
import { OutIcon } from '../out-icon'
import { ThingHead } from '../place-head'
import { Detail, Details } from '../service/detail'
import type { At } from '../shell/open'
import { Alert, AlertDescription, AlertTitle } from '../ui/alert'
import { Button } from '../ui/button'
import { Dot } from '../viz'
import { CancelBuildButton, RetryReportButton } from './actions'
import { BuildFacts, BuildLog, ImageRows, tookOf } from './boards'
import { CommitSays } from './commit'
import { Found, ImageBoard } from './detection'
import { Steps } from './steps'
import { useLiveBuild } from './use-live-build'

/** A build stands under its app's What changed. */
export const buildAt = (name: string): At => ({
  kind: 'app',
  name,
  tab: 'deployments',
  icon: true,
  postgres: false,
  vpn: false,
  build: 'Build',
})

/** One build: what it was of, how it went, what it made and what it wrote. */
export function BuildDetail({
  name,
  app,
  initial,
}: {
  name: string
  app: BuildPageApp | null
  initial: BuildView
}) {
  const site = useSite()
  const { build, open, now } = useLiveBuild(name, initial)
  const commit = useCommit(name, build.sha)
  const url = `https://github.com/${appRepo(site, name)}/commit/${build.sha}`

  return (
    <>
      <ThingHead
        at={buildAt(name)}
        title={commit?.message.split('\n')[0] ?? `Commit ${sha7(build.sha)}`}
        aside={<Actions name={name} app={app} build={build} />}
      >
        <State build={build} />
      </ThingHead>
      <div className="flex flex-col gap-11">
        <Problems name={name} build={build} open={open} />
        {commit != null && <CommitSays commit={commit} compare={url} />}
        <Details>
          <Detail title="Steps">
            <Steps build={build} open={open} />
          </Detail>
          <Detail title="Facts">
            <BuildFacts
              name={name}
              build={build}
              commit={commit}
              commitUrl={url}
              took={tookOf(build, open, now)}
            />
          </Detail>
          {build.digest !== null && (
            <Detail title="What it made">
              <ImageRows name={name} build={build} />
              <ImageBoard build={build} />
            </Detail>
          )}
          <Detail title="What the builder found">
            <Found build={build} />
          </Detail>
        </Details>
        <BuildLog build={build} open={open} />
      </div>
    </>
  )
}

function State({ build }: { build: BuildView }) {
  const { deploy, state } = build
  const says =
    state === 'failed'
      ? 'Failed, nothing changed for visitors'
      : deploy.kind === 'deployed' && deploy.result === 'ok'
        ? 'Built and put live'
        : deploy.kind === 'waiting'
          ? 'Built, going live'
          : isOpenBuild(state) || state !== 'succeeded'
            ? buildSays(state)
            : 'Built, not put live'
  return (
    <span className="inline-flex flex-wrap items-center gap-2">
      <Dot state={buildDot(state)} />
      {says}
      <span aria-hidden="true">·</span>
      {askedBy(build)}, <Ago at={build.createdAt} />
    </span>
  )
}

function Actions({
  name,
  app,
  build,
}: {
  name: string
  app: BuildPageApp | null
  build: BuildView
}) {
  const refusal =
    app === null
      ? 'No app by that name.'
      : !app.buildOnBox
        ? 'Building here is off for this app.'
        : undefined
  return (
    <>
      {/* Only while something runs: a build in line has nothing to stop yet. */}
      {isActiveBuildState(build.state) && <CancelBuildButton app={name} id={build.id} />}
      <BuildNowButton
        app={name}
        label="Build it again"
        disabled={refusal !== undefined}
        reason={refusal ?? 'Builds the newest code, even if it was built before.'}
      />
      {app !== null && build.deploy.kind === 'deployed' && app.stage !== 'off' && (
        <Button asChild variant="outline">
          <a href={`https://${app.effectiveHostname}`} target="_blank" rel="noreferrer">
            Open the app <OutIcon />
          </a>
        </Button>
      )}
    </>
  )
}

/** Why it did not work, and whether GitHub has heard. */
function Problems({ name, build, open }: { name: string; build: BuildView; open: boolean }) {
  if (build.error === null && build.reportFailure === null) return null
  return (
    <div className="flex flex-col gap-3">
      {build.error !== null && (
        <pre className="m-0 max-h-80 overflow-auto whitespace-pre-wrap rounded-xl bg-raised p-4 font-mono text-danger-ink text-ui [overflow-wrap:anywhere]">
          {build.error}
        </pre>
      )}
      {build.reportFailure !== null && (
        <Alert variant="warning">
          <AlertTitle>
            {open ? 'GitHub has not heard about this build' : 'GitHub has not heard how it ended'}
          </AlertTitle>
          <AlertDescription>
            <p className="m-0">{reportFailureText(build.reportFailure)}</p>
            <RetryReportButton app={name} id={build.id} />
          </AlertDescription>
        </Alert>
      )}
    </div>
  )
}
