import type { ReactNode } from 'react'
import { MONO } from '../../../components/tokens'
import { Chip, Facts, Section } from '../../../components/viz'
import { num } from '../../../lib/format'
import { jobName } from '../../../lib/jobs'
import type { Relay } from './shared'

// How mail leaves the server, and who may send it.

type Fact = { k: string; v: ReactNode }

export function HowItLeaves({ d, at }: { d: Relay; at: (ms: number) => string }) {
  const id = d.relay.identity
  const last = d.log?.deliveries.find((x) => x.ok)
  const rows: Fact[] = [
    ...(last === undefined ? [] : [{ k: 'The last one left', v: at(last.at) }]),
    ...(id === null
      ? []
      : [
          ...(id.alertTo === '' ? [] : [{ k: 'To', v: id.alertTo }]),
          ...(id.sender === '' ? [] : [{ k: 'From', v: id.sender }]),
          ...(id.smtpHost === ''
            ? []
            : [
                {
                  k: 'Through',
                  v: `${id.smtpHost}${id.smtpPort === null ? '' : `:${String(id.smtpPort)}`}`,
                },
              ]),
          ...(id.auth === false
            ? [{ k: 'Signs in', v: 'No' }]
            : id.user === null
              ? []
              : [{ k: 'Signs in as', v: id.user }]),
          ...(id.tls === null
            ? []
            : [
                {
                  k: 'Encrypted',
                  v: id.tls ? (
                    id.starttls === true ? (
                      'Yes, STARTTLS'
                    ) : (
                      'Yes, from the start'
                    )
                  ) : (
                    <Chip tone="warn">No</Chip>
                  ),
                },
              ]),
          ...(id.trustFile === null
            ? []
            : [{ k: 'Trusts', v: <span className={MONO}>{id.trustFile}</span> }]),
        ]),
  ]
  if (rows.length === 0) return null
  return (
    <Section title="How it leaves">
      <Facts list rows={rows} />
    </Section>
  )
}

export function WhoMay({ d, at }: { d: Relay; at: (ms: number) => string }) {
  const { system, own } = d
  const g = own.grafana
  const rows: Fact[] = [
    ...(system.smartd === true ? [{ k: 'Disk tests', v: 'When a disk is failing' }] : []),
    ...(system.zed === true ? [{ k: 'Storage', v: 'When a pool has errors' }] : []),
    ...(g === null || (g.contactPoints === null && g.failed === null)
      ? []
      : [
          {
            k: 'Alerts',
            v: [
              g.failed === null || g.failed === 0 ? 'Every one left' : lost(g.failed, null),
              g.contactPoints === null
                ? null
                : `${num(g.contactPoints)} contact ${g.contactPoints === 1 ? 'point' : 'points'}`,
            ]
              .filter((x) => x !== null)
              .join(', '),
          },
        ]),
    ...(own.healthchecks === null
      ? []
      : [{ k: 'Late jobs', v: lost(own.healthchecks.failed, own.healthchecks.sent) }]),
    ...own.apps.map((a) => ({ k: a, v: 'Its own mails' })),
  ]
  if (rows.length === 0 && system.onFailure.length === 0) return null
  return (
    <Section title="Who may send">
      <Facts list rows={rows} />
      {g?.lastFailure != null && (
        <p className="m-0 mt-3 text-muted-foreground text-note wrap-anywhere">
          {`The last alert that did not leave: ${at(g.lastFailure.at)}. ${g.lastFailure.error}`}
        </p>
      )}
      {system.onFailure.length > 0 && (
        <details className="mt-2 text-ui">
          <summary className="flex min-h-9 cursor-pointer items-center text-muted-foreground hover:text-foreground">
            {`${num(system.onFailure.length)} jobs, when they fail`}
          </summary>
          <ul className="m-0 mt-1 list-none columns-2 gap-x-8 p-0 max-rail:columns-1">
            {system.onFailure.map((u) => (
              <li key={u} className="truncate py-1" title={u}>
                {jobName(u.replace(/\.service$/, ''))}
              </li>
            ))}
          </ul>
        </details>
      )}
    </Section>
  )
}

const lost = (failed: number, sent: number | null): string =>
  [
    sent === null ? null : `${num(sent)} left`,
    failed > 0 ? `${num(failed)} did not` : sent === null ? 'Every one left' : null,
  ]
    .filter((x) => x !== null)
    .join(', ')
