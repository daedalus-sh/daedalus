import { Container } from 'lucide-react'
import { Ago } from '../../../components/ago'
import { useCut } from '../../../components/cut'
import { Figure, TWO } from '../../../components/figure'
import { Face, Row, Rows } from '../../../components/home/rows'
import { LogBoard } from '../../../components/logs'
import { PageState } from '../../../components/parts'
import { useNow } from '../../../components/poll'
import { Changelog } from '../../../components/release-notes'
import { useAddress } from '../../../components/server/addresses'
import { compareOf, Open, ServiceHead, verdictOf } from '../../../components/service-head'
import { BarList, Chip, Columns, Dot, Facts, Section } from '../../../components/viz'
import { called } from '../../../lib/called'
import { bytes, ms, num } from '../../../lib/format'
import { dated, whenOf } from '../../../lib/home'
import type { NetworkData } from '../data'
import { Requests } from './intercept-requests'

// Server › Network › Inspect: what the chosen services say to the internet, readable.

type Intercept = Extract<NetworkData, { tab: 'intercept' }>
type D = { d: Intercept }

export function InterceptView({ data: d }: { data: Intercept }) {
  const names = d.tenants.map((t) => called(t.name))
  const hosts = useCut(d.hosts, 8)
  return (
    <>
      <PageState>
        <span className="inline-flex items-center gap-2">
          <Dot state={d.reachable ? 'ok' : names.length > 0 ? 'bad' : 'off'} />
          {!d.reachable
            ? names.length > 0
              ? `It does not answer: ${names.join(' and ')} ${names.length === 1 ? 'has' : 'have'} no internet`
              : 'It does not answer'
            : names.length === 0
              ? 'No service is being read'
              : `What ${names.join(' and ')} ${names.length === 1 ? 'says' : 'say'} to the internet can be read`}
        </span>
      </PageState>
      <ServiceHead
        logo="/icon-mitmproxy.webp"
        name="mitmproxy"
        version={d.version}
        versionNote="from its image"
        verdict={d.reachable ? verdictOf(d.gap) : { label: 'Does not answer', tone: 'bad' }}
        compare={compareOf(d.gap, 'its image')}
        lede="Reads what a service says to the internet"
        actions={<Open name="mitmweb" host="mitm" />}
      />
      <div className="flex flex-col gap-11">
        <div className={TWO}>
          <Section title="Requests">
            <Hours d={d} />
          </Section>
          <Section title="Where they go">
            <BarList
              items={hosts.shown.map((h) => ({
                label: h.host,
                value: h.flows,
                display: num(h.flows),
              }))}
              empty="Nothing since it started"
            />
            {hosts.more}
          </Section>
        </div>
        <Who d={d} />
        <Requests recent={d.recent} many={d.tenants.length > 1} />
        <div className={TWO}>
          <Rules d={d} />
          <Certificate d={d} />
        </div>
      </div>
      <Changelog
        gap={d.gap}
        foot={
          <p className="explain">
            To update it takes a few seconds in which these services have no internet, and the
            requests kept here are gone.
          </p>
        }
      />
      <LogBoard
        source={{ container: 'intercept' }}
        title="A line for every request"
        neighbours={[
          {
            source: { unit: 'intercept-ca.service' },
            label: 'Certificate',
            role: 'Makes the certificate the services trust',
            note: 'Runs at every start of the server, before anything is read. A service that trusts nothing any more after a new certificate has to be started again.',
          },
        ]}
      />
    </>
  )
}

function Hours({ d }: D) {
  const now = useNow(true) ?? Date.now()
  const most = Math.max(0, ...d.hourly.map((p) => p.flows))
  const failed = d.day.failed ?? 0
  return (
    <Figure
      title={
        d.day.flows === null
          ? 'In a day'
          : `${num(d.day.flows)} in a day, ${failed === 0 ? 'none failed' : `${num(failed)} failed`}`
      }
      value={most === 0 ? undefined : `Peak ${num(most)} an hour`}
      from={d.hourly[0] === undefined ? undefined : whenOf(d.hourly[0].t, now)}
      to={d.hourly.length === 0 ? undefined : 'Now'}
    >
      <Columns
        points={d.hourly.map((p) => ({
          label: whenOf(p.t, now),
          value: p.flows,
          failed: p.failed,
        }))}
        height={120}
        empty="Nothing was measured yet"
      />
      <p className="explain">
        Failed is what did not get through. When the other side answers with an error, that is its
        answer and counts as got through.
      </p>
    </Figure>
  )
}

function Who({ d }: D) {
  const who = useAddress()
  return (
    <Section title="Being read">
      {d.tenants.length === 0 ? (
        <p className="m-0 text-muted-foreground text-ui">
          None. A service is added in the site files.
        </p>
      ) : (
        <Rows label="Being read">
          {d.tenants.map((t) => (
            <Row
              key={t.name}
              face={<Face owner={who(t.name).owner} icon={Container} />}
              name={called(t.name)}
              what={
                t.lastSeen === null ? (
                  'Asked for nothing since it started'
                ) : (
                  <>
                    Last <Ago at={t.lastSeen * 1000} />
                  </>
                )
              }
              more={[
                ...(t.note === '' ? [] : [t.note.charAt(0).toUpperCase() + t.note.slice(1)]),
                ...(t.avgMs === null ? [] : [`${ms(t.avgMs)} for an answer`]),
                `${bytes(t.sent)} sent, ${bytes(t.received)} received`,
              ].join(', ')}
              value={
                <>
                  {!t.declared && <Chip tone="warn">Not in the site files</Chip>}
                  {t.up === false && <Dot state="bad" />}
                  {t.up === false
                    ? 'Stopped'
                    : `${num(t.flows)} requests${t.errors > 0 ? `, ${num(t.errors)} failed` : ''}`}
                </>
              }
            />
          ))}
        </Rows>
      )}
      <p className="explain">
        Counted since the reader started
        {d.startedAt !== null && (
          <>
            {' '}
            (<Ago at={d.startedAt * 1000} />)
          </>
        )}
        . One line in a service's own settings adds it here, and without that line it goes out
        directly again.
      </p>
    </Section>
  )
}

function Rules({ d }: D) {
  return (
    <Section title="Answered here instead">
      {d.rules.length === 0 ? (
        <p className="m-0 text-muted-foreground text-ui">
          Nothing. Every request goes out as it is.
        </p>
      ) : (
        <Facts
          list
          rows={d.rules.map((r) => ({
            k: r.action === '' ? r.id : `${r.id}: ${r.action}`,
            v: r.hits === undefined ? r.match : `${num(r.hits)} times`,
          }))}
        />
      )}
      <p className="explain">
        A rule gives its own answer in place of the internet's, to try what a service does with it.
        Each is one file: {d.rules.map((r) => r.match).join(', ') || 'rules/<name>.py'}.
      </p>
    </Section>
  )
}

function Certificate({ d }: D) {
  return (
    <Section title="Its certificate">
      <Facts
        list
        rows={[
          { k: 'Name', v: /CN=([^,]+)/.exec(d.ca?.subject ?? '')?.[1] ?? 'Not known' },
          { k: 'Ends', v: d.caExpires === null ? 'Not known' : dated(d.caExpires.slice(0, 10)) },
          {
            k: 'Fingerprint',
            v: (
              // Breaks after a colon, never inside a pair.
              <span className="font-mono text-note">
                {d.ca?.fingerprint.replace(/:/g, ':\u200b') ?? 'Not known'}
              </span>
            ),
          },
        ]}
      />
      <p className="explain">
        Only the services above trust it; the server and your devices do not. Who has its key could
        read what those services say, so it never leaves the server.
      </p>
    </Section>
  )
}
