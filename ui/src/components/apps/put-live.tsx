import { useState } from 'react'
import type { AppPatch } from '../../lib/apps/replies'
import { cn } from '../../lib/cn'
import { ms } from '../../lib/format'
import type { AppTabData } from '../../lib/operation-types'
import { useSite } from '../../lib/site-context'
import { saveApp } from '../../server/registry'
import { Ago } from '../ago'
import { ARM_MS } from '../armed-confirm'
import { OutIcon } from '../out-icon'
import {
  CELL_MONO,
  CELL_NAME,
  CELL_QUIET,
  CELL_SUB,
  TABLE,
  TABLE_HEAD,
  TABLE_ROW,
  TableMore,
} from '../table'
import { Button } from '../ui/button'
import { useAction } from '../use-action'
import { startHere, useArmedKey, useOpener } from '../use-armed'
import { Dot, Section } from '../viz'
import { CommitTitle } from './commit-title'
import type { AppRecord } from './shared'

type Deploy = Extract<AppTabData, { kind: 'deployments' }>['deployments'][number]

const GRID = cn(
  'grid items-center gap-x-6',
  'grid-cols-[minmax(0,1fr)_7.5rem_7rem_4rem_6rem_9.5rem]',
  '@max-[60rem]/table:gap-x-4 @max-[60rem]/table:grid-cols-[minmax(0,1fr)_5.5rem_5rem_7.5rem]',
  '@max-[40rem]/table:grid-cols-[minmax(0,1fr)_auto]',
)
const WIDE = '@max-[60rem]/table:hidden'
const MID = '@max-[40rem]/table:hidden'
const FOLDED = 6

/** What tells a row from the one before it, when both are of the same code. */
const againOf = (d: Deploy, before: Deploy | undefined): string | null =>
  before === undefined || d.revision == null || d.revision !== before.revision
    ? null
    : d.digest === before.digest
      ? 'The same version, started again'
      : 'The same code, built again'

/** Each time a new version went live, and the way back to an earlier one. */
export function PutLive({ app, deploys }: { app: AppRecord; deploys: readonly Deploy[] }) {
  const site = useSite()
  const [all, setAll] = useState(false)
  const [asked, ask, unask] = useArmedKey<string>(ARM_MS)
  const [at, setAt] = useState<string | null>(null)
  const { run, busy, error } = useAction()
  const opener = useOpener(asked !== null, !busy)
  const patch = (p: AppPatch, from: string | null) => {
    setAt(from)
    run(() => saveApp({ data: { name: app.name, patch: p } }))
  }
  const current = deploys.find((d) => d.isCurrent)
  const held = app.image?.includes('@sha256:') === true
  if (deploys.length === 0) return null
  return (
    <Section
      title="Put live"
      note={
        held
          ? 'Held on one version: new builds do not go live.'
          : 'Each time the server started this app from a version it did not run before.'
      }
      aside={
        held ? (
          <>
            {error !== null && at === null && (
              <span role="alert" className="text-danger-ink">
                {error}
              </span>
            )}
            <Button
              type="button"
              size="sm"
              variant="outline"
              disabled={busy}
              onClick={() => patch({ image: null, deployEnable: true }, null)}
            >
              {busy && at === null ? 'Saving…' : 'Follow new builds again'}
            </Button>
          </>
        ) : undefined
      }
    >
      <ul className={TABLE} aria-label="Put live">
        <li className={cn(GRID, TABLE_HEAD)}>
          <span>Change</span>
          <span className={MID} />
          <span className={WIDE}>Version</span>
          <span className={cn('text-right', WIDE)}>Took</span>
          <span className={cn('text-right', MID)}>When</span>
          <span />
        </li>
        {(all ? deploys : deploys.slice(0, FOLDED)).map((d, i) => {
          const again = againOf(d, deploys[i + 1])
          return (
            <li key={d.id} className={cn(GRID, TABLE_ROW)}>
              <span className="min-w-0">
                <span className={cn(CELL_NAME, 'block')}>
                  {d.commitUrl === null || d.commitUrl === undefined ? (
                    (d.shortRevision ?? 'A version from before this was kept')
                  ) : (
                    <a
                      href={d.commitUrl}
                      target="_blank"
                      rel="noreferrer"
                      className="text-inherit"
                      title="See the code on GitHub"
                    >
                      {d.revision == null ? (
                        d.shortRevision
                      ) : (
                        <CommitTitle app={app.name} sha={d.revision} />
                      )}{' '}
                      <OutIcon />
                    </a>
                  )}
                </span>
                {again !== null && <span className={cn(CELL_SUB, 'block')}>{again}</span>}
                <span className={cn(CELL_SUB, 'hidden @max-[40rem]/table:block')}>
                  {d.result === 'ok' ? '' : 'Failed, '}
                  <Ago at={d.startedAt} />
                </span>
              </span>
              <span
                className={cn('inline-flex items-center gap-2 text-ui', MID)}
                title={d.httpCode === null ? undefined : `Its page answered ${d.httpCode}`}
              >
                {d.result !== 'ok' ? (
                  <>
                    <Dot state="bad" /> Failed
                  </>
                ) : d === current ? (
                  <>
                    <Dot state="ok" /> Live
                  </>
                ) : (
                  <span className="text-muted-foreground">Went well</span>
                )}
                {d.httpCode !== null && !d.httpCode.startsWith('2') && (
                  <span className="text-danger-ink">{d.httpCode}</span>
                )}
              </span>
              <span className={cn(CELL_MONO, WIDE)} title={d.digest}>
                {d.digest.replace('sha256:', '').slice(0, 12)}
              </span>
              <span className={cn(CELL_QUIET, 'text-right', WIDE)}>{ms(d.durationMs)}</span>
              <span className={cn(CELL_QUIET, 'text-right', MID)}>
                <Ago at={d.startedAt} />
              </span>
              <span className="text-right">
                {!app.managedInNix &&
                  d.result === 'ok' &&
                  d.digest !== current?.digest &&
                  // The newest time it was live is enough.
                  deploys.findIndex((x) => x.digest === d.digest) === i && (
                    <Button
                      type="button"
                      size="sm"
                      variant="outline"
                      ref={at === d.id ? opener : undefined}
                      disabled={busy || asked === d.id}
                      onClick={() => {
                        setAt(d.id)
                        ask(d.id)
                      }}
                    >
                      {busy && at === d.id ? 'Saving…' : 'Go back to this'}
                    </Button>
                  )}
              </span>
              {error !== null && at === d.id && (
                <span role="alert" className="col-span-full text-danger-ink text-ui">
                  {error}
                </span>
              )}
              {asked === d.id && (
                <div className="col-span-full mt-2 flex flex-wrap items-center gap-2 rounded-xl bg-raised p-3.5">
                  <span className="min-w-0 flex-1">
                    It starts this version when you apply, and new builds wait until you follow them
                    again. Its data stays as it is.
                  </span>
                  <Button
                    type="button"
                    size="sm"
                    onClick={() => {
                      unask()
                      patch(
                        {
                          image: `${site.registryHost}/${app.name}@sha256:${d.digest.replace('sha256:', '')}`,
                          deployEnable: false,
                        },
                        d.id,
                      )
                    }}
                  >
                    Go back
                  </Button>
                  <Button ref={startHere} type="button" size="sm" variant="ghost" onClick={unask}>
                    Cancel
                  </Button>
                </div>
              )}
            </li>
          )
        })}
        {deploys.length > FOLDED && (
          <TableMore
            open={all}
            onToggle={() => setAll(!all)}
            more={`Show all ${String(deploys.length)}`}
            less="Show the newest only"
          />
        )}
      </ul>
    </Section>
  )
}
