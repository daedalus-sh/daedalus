import { Link, useRouter } from '@tanstack/react-router'
import { ArrowRight } from 'lucide-react'
import { useState } from 'react'
import { AGENT_VERSION, RELEASE } from '../../host/controller/generated/constants'
import { ENGINE_REPO } from '../../lib/engine'
import { dateOf } from '../../lib/updates'
import type { EngineFacts } from '../../modules/system/data/updates'
import { fetchEngineUpdateStatus, requestEngineUpdateFn } from '../../server/updates'
import { Ago } from '../ago'
import { OutIcon } from '../out-icon'
import { usePolledStatus } from '../status'
import { MONO } from '../tokens'
import { Button } from '../ui/button'
import { Facts } from '../viz'
import { ranSays, Steps, Wrote } from './run'

// Daedalus itself: what runs, what the copy on this server holds, and moving one to the other.

export const short = (rev: string | null | undefined): string =>
  typeof rev === 'string' && rev !== '' ? rev.slice(0, 7) : 'unknown'

export const engineSays: Record<EngineFacts['verdict'], string> = {
  current: 'The newest',
  'behind-origin': 'A newer one is on GitHub',
  unpinned: 'A newer one is ready',
  released: 'A newer one is out',
  unknown: 'Not known now',
}

const PHASES = [
  'validating',
  'waiting',
  'resolving',
  'building',
  'committing',
  'switching',
  'verifying',
  'pushing',
]

/** What a release is called; its build where it does not say. */
const nameOf = (r: NonNullable<EngineFacts['release']>) => r.release ?? r.build

/** What runs and the release that is out, on a server that follows releases. */
const releaseRows = (e: EngineFacts) => [
  { k: 'Runs now', v: RELEASE },
  ...(e.release === null ? [] : [{ k: 'Newest', v: nameOf(e.release) }]),
  { k: 'Build', v: AGENT_VERSION },
  { k: 'Last looked', v: e.checkedAt === null ? 'Never' : <Ago at={e.checkedAt} /> },
]

/** What runs, what the copy on this server holds, and how that stands against GitHub. */
const cloneRows = (e: EngineFacts) => [
  {
    k: 'Runs now',
    v: (
      <span>
        <span className={MONO}>{short(e.pinned?.rev)}</span>
        {e.pinned?.lastModified != null && ` of ${dateOf(e.pinned.lastModified)}`}
      </span>
    ),
  },
  {
    k: 'The copy on the home computer',
    v:
      e.clone === null ? (
        'There is none'
      ) : (
        <span>
          <span className={MONO}>{short(e.clone.head)}</span>
          {e.clone.headAt != null && ` of ${dateOf(e.clone.headAt)}`}
        </span>
      ),
  },
  ...(e.clone === null
    ? []
    : [
        { k: 'Branch', v: e.clone.branch ?? 'None' },
        {
          k: 'Against GitHub',
          v:
            [
              (e.clone.behind ?? 0) > 0 ? `${String(e.clone.behind)} behind` : '',
              (e.clone.ahead ?? 0) > 0 ? `${String(e.clone.ahead)} not sent yet` : '',
              e.clone.dirty === true ? 'Changes not saved' : '',
            ]
              .filter(Boolean)
              .join(', ') || 'The same',
        },
        {
          k: 'Looked',
          v: e.clone.sync?.at == null ? 'Never' : dateOf(e.clone.sync.at),
        },
      ]),
]

/** Where what changed is told: the release's own page, or the commits between. */
const changesOf = (e: EngineFacts): string => {
  const repo = `https://github.com/${ENGINE_REPO}`
  if (e.follow === 'releases')
    return e.release === null ? `${repo}/releases` : `${repo}/releases/tag/${e.release.tag}`
  return e.pinned?.rev != null && e.clone?.head != null && e.verdict !== 'current'
    ? `${repo}/compare/${short(e.pinned.rev)}...${short(e.clone.head)}`
    : `${repo}/commits/main`
}

/** The update of Daedalus: its versions, its button, and how it goes. */
export function DaedalusUpdate({ e }: { e: EngineFacts }) {
  const router = useRouter()
  // A run that ended long ago is not told again; one that goes on is.
  const [here, setHere] = useState(false)
  const { status, running, refusal, start } = usePolledStatus({
    initial: e.status,
    fetch: () => fetchEngineUpdateStatus(),
    onSettle: () => void router.invalidate(),
  })
  const ahead = e.clone?.ahead ?? 0
  const none = e.verdict === 'current'
  const shown =
    running && status.state !== 'running' ? { ...status, state: 'running', phase: '' } : status
  const told = running || (here && refusal === null) ? ranSays(shown, 'Daedalus', false) : null
  return (
    <div className="flex flex-col gap-5">
      {told !== null && (
        <section className="flex flex-col gap-2">
          <h3 className="m-0 font-bold text-body">{told.title}</h3>
          <p className="m-0 text-body text-muted-foreground">
            {running ? 'This page starts again on the way, and comes back by itself.' : told.says}
          </p>
          {(running || shown.state === 'failed') && <Steps status={shown} only={PHASES} />}
          {!running && <Wrote status={shown} />}
        </section>
      )}
      <Facts list rows={e.follow === 'releases' ? releaseRows(e) : cloneRows(e)} />
      {e.override && (
        <p className="m-0 text-body text-muted-foreground">
          It is built from a copy you work on, so it does not update.{' '}
          <Link to="/settings" search={{ tab: 'developer' }}>
            Turn that off
          </Link>{' '}
          first.
        </p>
      )}
      {ahead > 0 && (
        <p className="m-0 text-body text-muted-foreground">
          {`${String(ahead)} ${ahead === 1 ? 'change is' : 'changes are'} on the home computer and not on GitHub. Send ${ahead === 1 ? 'it' : 'them'} first.`}
        </p>
      )}
      {refusal !== null && (
        <p role="alert" className="m-0 text-body text-danger-ink">
          {refusal}
        </p>
      )}
      <div className="flex flex-wrap items-center gap-2">
        <Button
          type="button"
          variant={none ? 'outline' : 'default'}
          disabled={running || e.override || ahead > 0}
          onClick={() => {
            setHere(true)
            start(async () => {
              const r = await requestEngineUpdateFn()
              return r.ok ? { ok: true, value: r.id } : { ok: false, reason: r.reason }
            })
          }}
        >
          {running
            ? 'Updating'
            : none
              ? 'Look for a newer one'
              : e.release === null
                ? 'Update Daedalus'
                : `Update to ${nameOf(e.release)}`}
        </Button>
        <Button asChild variant="ghost">
          <a href={changesOf(e)} target="_blank" rel="noreferrer">
            What changed <OutIcon />
          </a>
        </Button>
      </div>
      <p className="m-0 text-muted-foreground text-ui">
        The new version is built first, then started, then asked if it answers. If it does not, the
        old one comes back by itself.
      </p>
    </div>
  )
}

export const EngineVersions = ({ e }: { e: EngineFacts }) => {
  const to =
    e.release !== null
      ? nameOf(e.release)
      : e.verdict === 'unpinned'
        ? short(e.clone?.head)
        : e.verdict === 'behind-origin'
          ? 'the newest'
          : null
  return (
    <>
      {e.follow === 'releases' ? RELEASE : short(e.pinned?.rev)}
      {to !== null && (
        <>
          <ArrowRight aria-label="to" className="size-4" />
          <span className="font-semibold text-foreground">{to}</span>
        </>
      )}
    </>
  )
}
