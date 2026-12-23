// How a push reaches the builder, and how a build is reported beside its commit.

import { Link } from '@tanstack/react-router'
import { sha7 } from '../../lib/build-display'
import { DASH, num } from '../../lib/format'
import { appRepo } from '../../lib/site'
import { useSite } from '../../lib/site-context'
import { Ago } from '../ago'
import { OutIcon } from '../out-icon'
import { Dot, Facts, Section } from '../viz'
import type { Builder } from './builder'
import { BuildStateChip } from './builds'

type Github = Builder['github']
const LINE = 'border-border border-b py-2.5 text-ui last:border-b-0'
const OUT = 'text-muted-foreground hover:text-foreground'

export function GithubSection({ g }: { g: Github }) {
  const inst = g.installation
  const ok = inst !== null && inst.state === 'ok' && !inst.stale
  const last = g.deliveries.at(0)
  const told = g.reported.at(0)
  const missed = g.reported.filter((b) => !b.reported).length
  return (
    <Section title="GitHub" className="mt-11">
      <Facts
        list
        rows={[
          {
            k: 'Connected as',
            v: (
              <span className="inline-flex items-center gap-2">
                <Dot state={ok ? 'ok' : 'warn'} />
                {inst === null
                  ? 'Not read yet'
                  : `${inst.account?.login ?? 'No account'}${inst.state === 'ok' ? '' : `, ${inst.state}`}${inst.stale ? ', read long ago' : ''}`}
              </span>
            ),
          },
          {
            k: 'It told us of a push',
            v: last === undefined ? 'Not this week' : <Ago at={last.receivedAt} />,
          },
          {
            k: 'We told it how a build went',
            v:
              told === undefined ? (
                'Not yet'
              ) : (
                <span>
                  <Ago at={told.createdAt} />
                  {missed > 0 && `, ${num(missed)} not told yet`}
                </span>
              ),
          },
          {
            k: 'Calls with a wrong signature today',
            v:
              g.rejected24h === null ? (
                DASH
              ) : (
                <span className="inline-flex items-center gap-2">
                  {g.rejected24h > 0 && <Dot state="bad" />}
                  {g.rejected24h === 0 ? 'None' : num(g.rejected24h)}
                </span>
              ),
          },
          {
            k: 'Questions we may still ask this hour',
            v:
              g.rateLimit === null
                ? DASH
                : `${num(g.rateLimit.remaining)} of ${num(g.rateLimit.limit)}`,
          },
        ]}
      />
    </Section>
  )
}

export function Deliveries({ g }: { g: Github }) {
  if (g.deliveries.length === 0)
    return <p className="m-0 text-muted-foreground text-ui">Nothing this week.</p>
  return (
    <ul className="m-0 list-none p-0" aria-label="What GitHub told us">
      {g.deliveries.map((x) => (
        <li key={x.id} className={LINE}>
          <span className="flex justify-between gap-4">
            <span className="font-medium">
              {x.event}
              {x.action === null ? '' : `, ${x.action}`}
            </span>
            <span className="flex-none text-muted-foreground tabular-nums">
              <Ago at={x.receivedAt} />
            </span>
          </span>
          <span className="block text-muted-foreground text-note [overflow-wrap:anywhere]">
            {x.outcome}
          </span>
        </li>
      ))}
    </ul>
  )
}

export function Reported({ g }: { g: Github }) {
  const site = useSite()
  if (g.reported.length === 0)
    return <p className="m-0 text-muted-foreground text-ui">No build was reported yet.</p>
  return (
    <ul className="m-0 list-none p-0" aria-label="What we told GitHub">
      {g.reported.map((b) => {
        const repo = `https://github.com/${appRepo(site, b.app)}`
        return (
          <li key={b.id} className={LINE}>
            <span className="flex items-center justify-between gap-4">
              <Link
                to="/apps/$name/builds/$id"
                params={{ name: b.app, id: b.id }}
                className="min-w-0 truncate font-medium text-foreground"
              >
                {b.app}{' '}
                <code className="font-mono text-muted-foreground text-note">{sha7(b.sha)}</code>
              </Link>
              <span className="flex-none text-muted-foreground tabular-nums">
                <Ago at={b.createdAt} />
              </span>
            </span>
            <span className="mt-0.5 flex flex-wrap items-center gap-x-4 text-note">
              <BuildStateChip state={b.state} />
              <span className={b.reported ? 'text-muted-foreground' : 'text-warning-ink'}>
                {b.reported ? 'Told' : 'Not told yet'}
              </span>
              {b.checkRunId !== null && (
                <a
                  className={OUT}
                  href={`${repo}/runs/${String(b.checkRunId)}`}
                  target="_blank"
                  rel="noreferrer"
                >
                  Check <OutIcon />
                </a>
              )}
              {b.deploymentId !== null && (
                <a className={OUT} href={`${repo}/deployments`} target="_blank" rel="noreferrer">
                  Deployment <OutIcon />
                </a>
              )}
            </span>
          </li>
        )
      })}
    </ul>
  )
}
