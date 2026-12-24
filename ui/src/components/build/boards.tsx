import type { ReactNode } from 'react'
import {
  type BuildCommit,
  type BuildView,
  buildDurationMs,
  buildQueuedMs,
  type DeployOutcome,
  pushedTags,
  sha7,
} from '../../lib/build-display'
import { bytes, DASH, ms } from '../../lib/format'
import { appRepo } from '../../lib/site'
import { useSite } from '../../lib/site-context'
import type { Tone } from '../../lib/tone'
import { DAY_TIME, LocalTime } from '../ago'
import { askedBy } from '../apps/build-words'
import { OutIcon } from '../out-icon'
import { DetailRow } from '../service/detail'
import { CAPTION, EMPTY } from '../tokens'
import { Chip, Section } from '../viz'
import { FollowLog } from './follow-log'

const At = ({ at }: { at: string | null }) =>
  at === null ? DASH : <LocalTime at={at} opts={DAY_TIME} />

/** What there is to know of a build, a line each. */
export function BuildFacts({
  name,
  build,
  commit,
  commitUrl,
  took,
}: {
  name: string
  build: BuildView
  commit: BuildCommit | null | undefined
  commitUrl: string
  took: number | null
}) {
  const waited = buildQueuedMs(build)
  const d = build.detection
  const with_ = [
    build.resolvedStrategy ?? build.strategy,
    d?.node == null ? null : `Node ${d.node.version}`,
  ]
  return (
    <>
      <DetailRow k="Commit">
        <a
          href={commitUrl}
          target="_blank"
          rel="noreferrer"
          className="relative font-mono before:absolute before:-inset-x-1 before:-inset-y-2.5"
        >
          {sha7(build.sha)} <OutIcon />
        </a>
        {commit?.author != null && <> by {commit.author}</>}
      </DetailRow>
      <DetailRow k="Asked by" {...(build.actor === null ? {} : { title: build.actor })}>
        {askedBy(build)}
      </DetailRow>
      <DetailRow k="Asked for">
        <At at={build.createdAt} />
      </DetailRow>
      <DetailRow k="Took" {...(build.startedAt === null ? {} : { title: build.startedAt })}>
        {took === null ? DASH : ms(took)}
        {waited !== null && waited >= 1000 && `, after ${ms(waited)} in line`}
      </DetailRow>
      <DetailRow k="Then">
        <Outcome outcome={build.deploy} />
      </DetailRow>
      <DetailRow k="Built with">{with_.filter(Boolean).join(', ')}</DetailRow>
      <Told name={name} build={build} />
    </>
  )
}

function Told({ name, build }: { name: string; build: BuildView }) {
  const site = useSite()
  if (build.reportFailure !== null) return <DetailRow k="Told GitHub">Not yet</DetailRow>
  if (build.checkRunId === null && build.deploymentId === null)
    return <DetailRow k="Told GitHub">No</DetailRow>
  const base = `https://github.com/${appRepo(site, name)}`
  return (
    <DetailRow k="Told GitHub">
      <span className="inline-flex flex-wrap justify-end gap-x-4">
        {build.checkRunId !== null && (
          <a href={`${base}/runs/${String(build.checkRunId)}`} target="_blank" rel="noreferrer">
            Check <OutIcon />
          </a>
        )}
        {build.deploymentId !== null && (
          <a href={`${base}/deployments`} target="_blank" rel="noreferrer">
            Deployment <OutIcon />
          </a>
        )}
      </span>
    </DetailRow>
  )
}

/** The image a build left in the registry. */
export function ImageRows({ name, build }: { name: string; build: BuildView }) {
  const site = useSite()
  if (build.digest === null) return null
  const t = pushedTags(build.publish, build.sha, build.facts?.image?.tags)
  return (
    <>
      <DetailRow k="Image" title={build.imageRef ?? build.digest}>
        <code>
          {site.registryHost}/{name}
        </code>
      </DetailRow>
      <DetailRow k="Its number" title={build.digest}>
        <code>{build.digest.slice(0, 19)}</code>
      </DetailRow>
      {/* The tags the push left; without a reading, the ones it should have left. */}
      <DetailRow k={t.actual ? 'Tags' : 'Tags, expected'}>
        {t.tags.map((tag) => (
          <code key={tag} title={tag} className="ml-3">
            {tag.length > 20 ? `${tag.slice(0, tag.indexOf('-') + 8)}…` : tag}
          </code>
        ))}
      </DetailRow>
      <DetailRow k="Size" title="Compressed, as it is downloaded">
        {bytes(build.sizeBytes)}
      </DetailRow>
    </>
  )
}

function Outcome({ outcome }: { outcome: DeployOutcome }): ReactNode {
  switch (outcome.kind) {
    case 'none':
      return 'Nothing went live'
    case 'candidate':
      return 'A try-out: published, never put live'
    case 'pinned':
      return outcome.why === 'frozen'
        ? 'Not put live: new builds do not go live by themselves'
        : 'Not put live: the app is held on another image'
    case 'waiting':
      return 'Going live'
    case 'deployed':
      return (
        <span className={outcome.result === 'ok' ? undefined : 'text-danger-ink'}>
          {outcome.result === 'ok' ? 'Went live' : `Went live with a problem: ${outcome.result}`}
          {outcome.httpCode !== null && outcome.result !== 'ok'
            ? ` (it answered ${String(outcome.httpCode)})`
            : ''}
          , <At at={outcome.at} />
        </span>
      )
  }
}

export const LOG_TONE: Record<string, Tone> = {
  error: 'bad',
  warn: 'warn',
  deprecation: 'warn',
  suggestion: 'info',
}

/**
 * Railpack names its documentation by path (`/config/…`), against its own site.
 * An absolute URL is passed through, so a version that starts writing one does
 * not turn into `https://railpack.com/https://…`.
 */
export const docsUrl = (path: string): string =>
  /^https?:\/\//i.test(path)
    ? path
    : `https://railpack.com${path.startsWith('/') ? '' : '/'}${path}`

/** Everything the build wrote. */
export function BuildLog({ build, open }: { build: BuildView; open: boolean }) {
  return (
    <Section title="What it wrote" aside={open ? <Chip tone="info">following</Chip> : undefined}>
      {build.log.available ? (
        <FollowLog text={build.log.text} />
      ) : (
        <p className={EMPTY}>
          {build.state === 'queued'
            ? 'It starts when the build does.'
            : 'Nothing was kept of this build.'}
        </p>
      )}
      {build.log.available && (
        <p className={CAPTION}>
          {build.log.truncated ? `The last 64 KB of ${bytes(build.log.sizeBytes)}. ` : ''}
          Passwords and keys are taken out.
        </p>
      )}
    </Section>
  )
}

export const tookOf = (build: BuildView, open: boolean, now: number | null) =>
  open && now === null ? null : buildDurationMs(build, now ?? 0)
