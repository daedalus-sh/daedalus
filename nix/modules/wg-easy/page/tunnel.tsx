import { Find, useCut } from '@daedalus/ui/components/cut'
import { Daily, TWO } from '@daedalus/ui/components/figure'
import { Face, Row, Rows } from '@daedalus/ui/components/home/rows'
import { LogBoard } from '@daedalus/ui/components/logs'
import { Changelog } from '@daedalus/ui/components/release-notes'
import { useAddress } from '@daedalus/ui/components/server/addresses'
import { compareOf, LinkRow, ServiceHead, verdictOf } from '@daedalus/ui/components/service-head'
import { Dot, Facts, Section } from '@daedalus/ui/components/viz'
import { ms, num, until } from '@daedalus/ui/lib/format'
import { stripBaseDomain } from '@daedalus/ui/lib/site'
import { useSite } from '@daedalus/ui/lib/site-context'
import { Globe } from 'lucide-react'
import { useState } from 'react'
import type { Inbound } from './network.wireguard.page'

// The way in for everyone: Cloudflare, over a connection that the server itself opens.

type Tunnel = Inbound['tunnel']

export function CfTunnelView({ t }: { t: Tunnel }) {
  return (
    <>
      <ServiceHead
        logo="/icon-cloudflare.svg"
        name="Cloudflare tunnel"
        version={t.version}
        versionNote="from Cloudflare, which sees what is connected"
        verdict={verdictOf(t.gap)}
        compare={compareOf(t.gap, 'Cloudflare')}
        lede="Brings visitors from the internet"
      />
      <LinkRow
        links={[
          { label: 'Cloudflare dashboard', href: 'https://one.dash.cloudflare.com/' },
          { label: 'cloudflared', href: 'https://github.com/cloudflare/cloudflared' },
          {
            label: 'Docs',
            href: 'https://developers.cloudflare.com/cloudflare-one/networks/connectors/cloudflare-tunnel/',
          },
        ]}
      />
      <div className="flex flex-col gap-11">
        <div className={TWO}>
          <Section title="Visits from the internet">
            <Daily
              title="Requests a day"
              days={t.daily.map((d) => ({ date: d.date, value: d.requests }))}
              empty="Nothing was measured yet"
            />
          </Section>
          <Connection t={t} />
        </div>
        <Published t={t} />
      </div>
      <Changelog gap={t.gap} />
      <LogBoard
        source={{ container: 'cloudflared' }}
        title="What holds the connection wrote"
        neighbours={[
          {
            source: { unit: 'cloudflared-route-sync.service' },
            label: 'Public names',
            role: 'Tells Cloudflare which addresses are public',
            note: 'Writes one name for each public address into the domain. A name that was never written does not open, even while the connection is well: this is where that is told.',
          },
        ]}
      />
    </>
  )
}

/** Cloudflare names a place by its airport: the cities near most homes, else the airport itself. */
const CITY: Record<string, string> = {
  ams: 'Amsterdam',
  arn: 'Stockholm',
  atl: 'Atlanta',
  bog: 'Bogotá',
  bos: 'Boston',
  cdg: 'Paris',
  den: 'Denver',
  dfw: 'Dallas',
  dub: 'Dublin',
  ewr: 'Newark',
  eze: 'Buenos Aires',
  fra: 'Frankfurt',
  gig: 'Rio de Janeiro',
  gru: 'São Paulo',
  hkg: 'Hong Kong',
  iad: 'Washington',
  lax: 'Los Angeles',
  lhr: 'London',
  lim: 'Lima',
  lis: 'Lisbon',
  mad: 'Madrid',
  mex: 'Mexico City',
  mia: 'Miami',
  mxp: 'Milan',
  nrt: 'Tokyo',
  ord: 'Chicago',
  scl: 'Santiago',
  sea: 'Seattle',
  sin: 'Singapore',
  sjc: 'San Jose',
  syd: 'Sydney',
  yyz: 'Toronto',
  zrh: 'Zurich',
}
const cityOf = (colo: string): string => {
  const at = colo.replace(/\d+$/, '').toLowerCase()
  return CITY[at] ?? at.toUpperCase()
}

function Connection({ t }: { t: Tunnel }) {
  const well = t.status === 'healthy'
  return (
    <Section title="The connection">
      <Facts
        list
        rows={[
          {
            k: 'Now',
            v: (
              <span className="inline-flex items-center gap-2">
                <Dot state={t.status === null ? 'off' : well ? 'ok' : 'bad'} />
                {t.status === null ? 'Not known' : well ? 'Connected' : t.status}
              </span>
            ),
          },
          { k: 'Without a break for', v: until(t.heldForSeconds) },
          { k: 'Lines', v: num(t.connections) },
          {
            k: 'They end in',
            v:
              t.edges.length === 0
                ? 'Not known'
                : [...new Set(t.edges.map((e) => cityOf(e.colo)))].join(', '),
          },
          { k: 'There and back', v: ms(t.rttMs) },
          { k: 'Requests an hour', v: num(t.requestsPerHour) },
          { k: 'Being answered now', v: num(t.inFlight) },
          {
            k: 'Errors',
            v:
              t.errors !== null && t.errors > 0 ? (
                <span className="text-danger-ink">{num(t.errors)}</span>
              ) : (
                num(t.errors)
              ),
          },
        ]}
      />
      {t.cfError !== null && (
        <p className="m-0 mt-3 text-muted-foreground text-ui">
          {`Cloudflare did not say everything: ${t.cfError}`}
        </p>
      )}
      <p className="explain">
        The server opens the lines, so the router lets nobody in. They end in different rooms: when
        one of them fails, the others carry on.
      </p>
    </Section>
  )
}

function Published({ t }: { t: Tunnel }) {
  const site = useSite()
  const who = useAddress()
  const [q, setQ] = useState('')
  const rows = t.published
    .filter((p) => p.hostname.includes(q.trim().toLowerCase()))
    .sort((a, b) => a.hostname.localeCompare(b.hostname))
  const { shown, more } = useCut(rows, 10, q !== '')
  // Nearly all go to one door. Only another one is worth a word.
  const door = t.published[0]?.service
  return (
    <Section
      title="Open to the internet"
      aside={
        t.published.length > 10 ? (
          <Find value={q} onChange={setQ} label="Find an address" />
        ) : undefined
      }
    >
      {t.published.length === 0 ? (
        <p className="m-0 text-muted-foreground text-ui">
          {t.cfError === null
            ? 'Cloudflare did not say which addresses it serves.'
            : 'The list could not be read now.'}
        </p>
      ) : (
        <>
          <Rows label="Open to the internet">
            {shown.map((p) => (
              <Row
                key={p.hostname}
                face={<Face owner={who(p.hostname).owner} icon={Globe} />}
                name={stripBaseDomain(site, p.hostname)}
                what={p.hostname}
                value={p.service === door ? undefined : p.service.replace(/^https?:\/\//, '')}
              />
            ))}
          </Rows>
          {more}
        </>
      )}
      <p className="explain">
        Cloudflare's own list, which is the only one that decides. What is not in it does not open
        from the internet.
        {door !== undefined && ` They go to ${door.replace(/^https?:\/\//, '')}, the web door.`}
      </p>
    </Section>
  )
}
