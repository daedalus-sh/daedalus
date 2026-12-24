import type { ReactNode } from 'react'
import { MONO } from '../../../components/tokens'
import { Chip, Facts, Section } from '../../../components/viz'
import { called } from '../../../lib/called'
import { num } from '../../../lib/format'
import type { Relay } from './shared'

// How mail leaves the server, and who may send it.

type Fact = { k: string; v: ReactNode }

export function HowItLeaves({ d, at }: { d: Relay; at: (ms: number) => string }) {
  const id = d.relay.identity
  const last = d.log?.deliveries.find((x) => x.ok)
  const rows: Fact[] = [
    ...(last === undefined ? [] : [{ k: 'The last one', v: at(last.at) }]),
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
    <Section title="How it is sent">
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
              g.failed === null || g.failed === 0 ? 'All sent' : lost(g.failed, null),
              g.contactPoints === null
                ? null
                : `in ${num(g.contactPoints)} ${g.contactPoints === 1 ? 'way' : 'ways'}`,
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
          {`The last alert that was not sent: ${at(g.lastFailure.at)}. ${said(g.lastFailure.error)}`}
        </p>
      )}
      {system.onFailure.length > 0 && (
        <details className="mt-2 text-ui">
          <summary className="flex min-h-9 cursor-pointer items-center text-muted-foreground max-rail:min-h-11 hover:text-foreground">
            {`${num(system.onFailure.length)} jobs, when they fail`}
          </summary>
          <ul className="m-0 mt-1 list-none columns-2 gap-x-8 p-0 max-rail:columns-1">
            {system.onFailure.map((u) => (
              <li key={u} className="truncate py-1" title={u}>
                {called(u)}
              </li>
            ))}
          </ul>
        </details>
      )}
    </Section>
  )
}

/** Without the steps Grafana was at when it broke: only what went wrong. */
const said = (error: string): string => {
  const s = error.replace(/^.*?attempts: /, '')
  return s.charAt(0).toUpperCase() + s.slice(1)
}

const lost = (failed: number, sent: number | null): string =>
  [
    sent === null ? null : `${num(sent)} sent`,
    failed > 0 ? `${num(failed)} not sent` : sent === null ? 'All sent' : null,
  ]
    .filter((x) => x !== null)
    .join(', ')
