import { Daily, TWO } from '@daedalus/ui/components/figure'
import { LogBoard } from '@daedalus/ui/components/logs'
import { PageState } from '@daedalus/ui/components/parts'
import { Changelog } from '@daedalus/ui/components/release-notes'
import { compareOf, LinkRow, ServiceHead, verdictOf } from '@daedalus/ui/components/service-head'
import { Dot, Section } from '@daedalus/ui/components/viz'
import { num } from '@daedalus/ui/lib/format'
import type { NetworkData } from '@daedalus/ui/modules/network/data'
import { Answers, Busiest, Certificates, Door } from './proxy-boards'
import { Addresses } from './proxy-routes'

// Server › Network › Traffic: the one door that every address goes through, what came through it, and
// what stands in front of each address.

export type ProxyData = Extract<NetworkData, { tab: 'proxy' }>

export default function TraefikView({ data: d }: { data: ProxyData }) {
  const { traffic, counts } = d
  const off = d.routes.filter((r) => r.disabled).length
  const ending = d.certs.some((c) => c.days < 14 && c.covers > 0)
  const bad = counts.errors > 0 || off > 0
  return (
    <>
      <PageState>
        <span className="inline-flex items-center gap-2">
          <Dot
            state={
              bad || ending ? 'bad' : traffic.rpm === null && d.version === null ? 'off' : 'ok'
            }
          />
          {counts.errors > 0
            ? `${num(counts.errors)} ${counts.errors === 1 ? 'address' : 'addresses'} could not be set up`
            : off > 0
              ? `${num(off)} ${off === 1 ? 'address is' : 'addresses are'} turned off by a fault`
              : ending
                ? 'The certificate ends soon'
                : traffic.rpm === null
                  ? 'How busy it is could not be read now'
                  : `${num(traffic.rpm)} requests a minute`}
        </span>
      </PageState>
      <ServiceHead
        logo="/icon-traefik.svg"
        name="Traefik"
        version={d.version}
        versionNote={
          d.codename === null ? 'it says so itself' : `“${d.codename}”, it says so itself`
        }
        verdict={verdictOf(d.gap)}
        compare={compareOf(d.gap, 'Traefik itself, as it runs')}
        lede="The web door: every address goes through it"
      />
      <LinkRow
        links={[
          { label: 'Traefik', href: d.dashboardUrl },
          { label: 'Docs', href: 'https://doc.traefik.io/traefik/' },
          { label: 'GitHub', href: 'https://github.com/traefik/traefik' },
        ]}
      />
      <div className="flex flex-col gap-11">
        <div className={TWO}>
          <Section title="Requests">
            <Daily
              title="A day"
              days={traffic.daily.map((p) => ({ date: p.date, value: p.requests }))}
              empty={
                traffic.dailyState === 'disabled'
                  ? 'Measuring is turned off'
                  : traffic.dailyState === 'unavailable'
                    ? 'This could not be read now'
                    : 'Nothing was measured yet'
              }
            />
          </Section>
          <Answers d={d} />
        </div>
        <Addresses d={d} />
        <div className={TWO}>
          <Busiest d={d} />
          <Door d={d} />
        </div>
        <Certificates d={d} />
      </div>
      <Changelog gap={d.gap} />
      <LogBoard
        source={{ container: 'traefik' }}
        title="The web door wrote"
        foot={
          <p className="explain">
            Its starts, its certificates, and the addresses that it could not set up. Single
            requests are not here.
          </p>
        }
      />
    </>
  )
}
