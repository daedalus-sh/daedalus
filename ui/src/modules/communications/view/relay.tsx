import { Mail } from 'lucide-react'
import { Figure, TWO } from '../../../components/figure'
import { LogBoard, type LogNeighbour } from '../../../components/logs'
import { PageState } from '../../../components/parts'
import { useNow } from '../../../components/poll'
import { Columns, Dot, Section } from '../../../components/viz'
import { num } from '../../../lib/format'
import { dayOf, timeOf } from '../../../lib/home'
import { Callers, Sent } from './relay-sent'
import { HowItLeaves, WhoMay } from './relay-setup'
import type { Relay } from './shared'

// Server › Health › Mail: every mail the server sends about itself, and whether it arrived.

export function RelayView({ data: d }: { data: Relay }) {
  const now = useNow(true) ?? Date.now()
  const { log, relay } = d
  const stale =
    d.logState === 'stale' ||
    d.senderLogs?.healthchecks.state === 'stale' ||
    d.senderLogs?.grafana.state === 'stale'
  const lastFailed = log?.deliveries.find((x) => !x.ok)
  const lost = relay.failed30d ?? 0
  const all = log?.deliveries.length ?? 0
  const at = (ms: number) => `${dayOf(ms / 1000, now)}, ${timeOf(ms / 1000)}`
  const day = (s: string | undefined) =>
    s === undefined ? undefined : dayOf(Date.parse(`${s}T12:00`) / 1000, now)
  const most = d.days.reduce((n, x) => Math.max(n, x.sent + x.failed), 0)
  const busiest = most === 0 ? undefined : d.days.find((x) => x.sent + x.failed === most)
  const sum = d.days.reduce((n, x) => n + x.sent + x.failed, 0)
  return (
    <>
      <PageState>
        <span className="inline-flex items-center gap-2">
          <Dot state={relay.failing ? 'bad' : relay.sent30d === null ? 'off' : 'ok'} />
          {relay.sent30d === null
            ? 'What was sent could not be read now'
            : `${log?.capped === true ? 'At least ' : ''}${num(relay.sent30d)} mails in ${num(d.windowDays)} days, ${
                relay.failing
                  ? 'and the last one did not leave'
                  : lost === 0
                    ? 'every one left'
                    : `${num(lost)} did not leave`
              }`}
        </span>
      </PageState>
      <div className="flex flex-col gap-11">
        {relay.failing && lastFailed !== undefined && (
          <Section title="Mail does not leave">
            <p className="m-0 flex items-start gap-2.5 rounded-xl bg-raised p-4 text-ui">
              <Mail aria-hidden="true" className="mt-0.5 size-4 flex-none text-danger-ink" />
              <span className="min-w-0 wrap-anywhere">
                {`Since ${at(lastFailed.at)}. ${lastFailed.error ?? 'The mail server gave no reason.'} Until it works again, no alert reaches you by mail.`}
              </span>
            </p>
          </Section>
        )}
        {log !== null && (
          <div className={TWO}>
            <Section
              title="Mails a day"
              aside={
                d.days.length < 7
                  ? undefined
                  : `About ${num((sum / d.days.length) * 7, sum * 7 < d.days.length * 10 ? 1 : 0)} a week`
              }
            >
              <Figure
                title={`${num(d.days.filter((x) => x.sent + x.failed > 0).length)} of ${num(d.days.length)} days had mail`}
                value={
                  busiest === undefined
                    ? undefined
                    : `Most on ${lowerDay(day(busiest.day) ?? busiest.day)}, ${num(most)}`
                }
                from={day(d.days[0]?.day)}
                to="Today"
              >
                <Columns
                  points={d.days.map((x) => ({
                    label: day(x.day) ?? x.day,
                    value: x.sent + x.failed,
                    failed: x.failed,
                  }))}
                  height={120}
                  empty="Nothing was sent"
                />
              </Figure>
            </Section>
            <Callers callers={d.callers} at={(ms) => dayOf(ms / 1000, now)} />
          </div>
        )}
        {log !== null && all > 0 && <Sent log={log} failing={relay.failing} at={at} />}
        <div className={TWO}>
          <HowItLeaves d={d} at={at} />
          <WhoMay d={d} at={at} />
        </div>
        {stale && (
          <p className="m-0 text-muted-foreground text-note">
            The logs do not answer now. These are the last ones that were read.
          </p>
        )}
      </div>
      <LogBoard
        source={{ units: 'notify-email@.+' }}
        title="What sends the alerts wrote"
        neighbours={senders(d.system)}
      />
    </>
  )
}

/** "Today" and "Yesterday" within a sentence; a weekday and a month keep theirs. */
const lowerDay = (s: string): string => (/^(Today|Yesterday)$/.test(s) ? s.toLowerCase() : s)

/** The other two that send mail by themselves, each with its own log. */
function senders(system: Relay['system']): LogNeighbour[] {
  return [
    ...(system.smartd === true
      ? [
          {
            source: { unit: 'smartd.service' },
            label: 'Testing the disks',
            role: 'smartd: a mail when a disk is failing',
            note: 'Whether its own mails left is written here.',
          },
        ]
      : []),
    ...(system.zed === true
      ? [
          {
            source: { unit: 'zfs-zed.service' },
            label: 'Watching the storage',
            role: 'ZED: a mail when a pool has errors',
            note: 'Whether its own mails left is written here.',
          },
        ]
      : []),
  ]
}
