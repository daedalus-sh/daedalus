import { useCut } from '@daedalus/ui/components/cut'
import { ProblemBox } from '@daedalus/ui/components/home/problems'
import { useVerdict } from '@daedalus/ui/components/home/reads'
import { Face, Row, Rows } from '@daedalus/ui/components/home/rows'
import { LogBoard } from '@daedalus/ui/components/logs'
import { PageState } from '@daedalus/ui/components/parts'
import { Changelog } from '@daedalus/ui/components/release-notes'
import { page } from '@daedalus/ui/components/server/overview'
import { compareOf, Open, ServiceHead, verdictOf } from '@daedalus/ui/components/service-head'
import {
  CELL_NAME,
  CELL_QUIET,
  TABLE,
  TABLE_EMPTY,
  TABLE_HEAD,
  TABLE_ROW,
} from '@daedalus/ui/components/table'
import { Dot, Section } from '@daedalus/ui/components/viz'
import { cn } from '@daedalus/ui/lib/cn'
import { num, since } from '@daedalus/ui/lib/format'
import type { MonitoringData } from '@daedalus/ui/modules/monitoring/data'
import { BellOff, Mail } from 'lucide-react'

// Server › Health › Alerts: what is wrong now, where it tells you, what it watches, and what is quiet
// on purpose.

type Alerts = Extract<MonitoringData, { tab: 'alerts' }>

export default function AlertsView({ data: d }: { data: Alerts }) {
  const verdict = useVerdict().value
  const firing = d.active.filter((a) => a.name !== '')
  return (
    <>
      <PageState>
        <span className="inline-flex items-center gap-2">
          <Dot state={d.rules === null ? 'off' : (d.firing ?? 0) > 0 ? 'warn' : 'ok'} />
          {d.rules === null
            ? 'The alerts could not be read now'
            : (d.firing ?? 0) > 0
              ? `${num(d.firing)} of ${num(d.rules)} alerts ${d.firing === 1 ? 'is' : 'are'} on`
              : `${num(d.rules)} alerts, all quiet`}
        </span>
      </PageState>
      <ServiceHead
        logo="/icon-grafana.svg"
        name="Grafana"
        version={d.grafana.version}
        versionNote="from Grafana itself"
        verdict={verdictOf(d.gap)}
        compare={compareOf(d.gap, 'as it says itself')}
        lede={`Watches the figures and sends the alerts${d.grafana.dashboards === null ? '' : `, with ${num(d.grafana.dashboards)} dashboards`}`}
        actions={<Open name="Grafana" host="grafana" />}
      />
      <div className="flex flex-col gap-11">
        {verdict !== null && verdict.home.concerns.length > 0 && <ProblemBox verdict={verdict} />}
        {firing.length > 0 && (
          <Section title="On now">
            <Rows label="On now">
              {firing.map((a) => (
                <Row
                  key={`${a.folder}-${a.name}`}
                  face={<Face icon={BellOff} />}
                  name={a.name}
                  what={a.summary}
                  more={`In ${a.folder}`}
                  value={
                    <>
                      <Dot
                        state={
                          a.severity === 'critical' || a.severity === 'serious' ? 'bad' : 'warn'
                        }
                      />
                      {a.severity === 'unknown' ? 'Waiting to be sure' : a.severity}
                    </>
                  }
                />
              ))}
            </Rows>
          </Section>
        )}
        <Section title="Where it tells you">
          <Rows label="Where it tells you">
            <Row
              to={page('communications', 'relay')}
              face={<Face icon={Mail} />}
              name="Mail"
              what={
                d.mail.failing
                  ? 'The last mail did not leave'
                  : d.mail.lastSend === null
                    ? 'Nothing was sent in 30 days'
                    : `To ${d.mail.identity?.alertTo ?? 'you'}, the last one ${since(d.mail.lastSend.agoSeconds)}`
              }
              value={
                <>
                  {d.mail.failing && <Dot state="bad" />}
                  {d.mail.sent30d === null
                    ? 'Not known'
                    : `${num(d.mail.sent30d)} in 30 days${(d.mail.failed30d ?? 0) > 0 ? `, ${num(d.mail.failed30d)} failed` : ''}`}
                </>
              }
            />
          </Rows>
          <p className="explain">
            Only by mail
            {d.delivery.contactPoints === null
              ? ''
              : `, through ${num(d.delivery.contactPoints)} contact ${d.delivery.contactPoints === 1 ? 'point' : 'points'} of Grafana`}
            . If names do not resolve at home, no mail can leave to say so.
            {d.logState === 'stale' &&
              ' The mail log could not be read again: this is from before.'}
          </p>
        </Section>
        <Watches d={d} />
        <Section title="Quiet on purpose">
          {verdict === null || verdict.home.muted.length === 0 ? (
            <p className="m-0 text-muted-foreground text-ui">Nothing. Every alert may reach you.</p>
          ) : (
            <Rows label="Quiet on purpose">
              {verdict.home.muted.map((m) => (
                <Row
                  key={m.name}
                  to={{ to: '/problems' }}
                  face={<Face owner={m.owner} icon={BellOff} />}
                  name={m.name}
                  what={m.says}
                />
              ))}
            </Rows>
          )}
        </Section>
      </div>
      <Changelog gap={d.gap} />
      {d.mcp !== null && (
        <Changelog
          gap={d.mcp.gap}
          title="What changed, Claude"
          foot={
            <p className="explain">
              What Claude reads the figures, the logs and the alerts with. It can change nothing.
            </p>
          }
        />
      )}
      <GrafanaLogs mcp={d.mcp !== null} />
    </>
  )
}

const GRID =
  'grid items-center gap-x-6 grid-cols-[minmax(0,1fr)_16rem] @max-[40rem]/table:grid-cols-[minmax(0,1fr)_auto]'

/** A rule of its file: it says of itself only if it is on. */
function Watches({ d }: { d: Alerts }) {
  const rank = (s: string) => (s === 'firing' ? 0 : s === 'pending' ? 1 : 2)
  const rows = [...(d.watches ?? [])].sort((a, b) => rank(a.state) - rank(b.state))
  const { shown, more } = useCut(rows, 12)
  return (
    <Section title="What it watches" aside={num(d.rules)}>
      {d.byFolder.length > 1 && (
        <p className="m-0 mb-3 text-body text-muted-foreground">
          {d.byFolder.map((f) => `${f.label} ${num(f.value)}`).join(', ')}
        </p>
      )}
      <ul className={TABLE} aria-label="What it watches">
        <li className={cn(GRID, TABLE_HEAD)}>
          <span>Alert</span>
          <span>Now</span>
        </li>
        {rows.length === 0 && (
          <li className={TABLE_EMPTY}>
            {d.rules === null ? 'The alerts could not be read now.' : 'There is no alert.'}
          </li>
        )}
        {shown.map((r, i) => (
          // biome-ignore lint/suspicious/noArrayIndexKey: two rules may share a name.
          <li key={`${r.name} ${String(i)}`} className={cn(GRID, TABLE_ROW)}>
            <span className={CELL_NAME}>{r.name}</span>
            <span className={cn(CELL_QUIET, 'inline-flex items-center gap-2')}>
              {r.state === 'firing' && <Dot state="bad" />}
              {r.state === 'pending' && <Dot state="warn" />}
              {r.paused
                ? 'Turned off'
                : r.state === 'firing'
                  ? 'On'
                  : r.state === 'pending'
                    ? 'Waiting to be sure'
                    : 'Quiet'}
            </span>
          </li>
        ))}
      </ul>
      {more}
      <p className="explain">
        They come with Daedalus and with your setup. A change made in Grafana itself is gone at its
        next start.
      </p>
    </Section>
  )
}

function GrafanaLogs({ mcp }: { mcp: boolean }) {
  return (
    <LogBoard
      source={{ container: 'grafana' }}
      title="What Grafana wrote"
      neighbours={[
        {
          source: { unit: 'daedalus-switch-quiet.service' },
          label: 'Quiet during a change',
          role: 'keeps restarts from sending mail for 25 minutes',
          note: 'Runs on every rebuild, also one started by hand. Look here if a rebuild still sent a mail.',
        },
        {
          source: { unit: 'daedalus-boot-quiet.service' },
          label: 'Quiet after a start',
          role: 'keeps a start from sending mail for 20 minutes',
          note: 'Nothing is lost: what is still wrong when it ends is sent then.',
        },
        ...(mcp
          ? [
              {
                source: { container: 'mcp-grafana' },
                label: 'Reading with Claude',
                role: 'lets Claude read, and never write',
                note: 'If it answers 401, its key was taken back: the part below makes a new one when the file with the key is deleted.',
              },
              {
                source: { unit: 'grafana-mcp-token.service' },
                label: 'Its key',
                role: 'makes the key it reads Grafana with',
                note: 'Runs at each start and on a rebuild that changes it.',
              },
              {
                source: { unit: 'grafana-mcp-litellm-token.service' },
                label: 'Its key, for LiteLLM',
                role: 'hands LiteLLM the key it asks with',
                note: 'After the key is changed, restart LiteLLM: this runs again first.',
              },
            ]
          : []),
      ]}
    />
  )
}
