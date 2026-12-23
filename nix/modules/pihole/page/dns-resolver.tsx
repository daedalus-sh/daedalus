import { Figure, TWO } from '@daedalus/ui/components/figure'
import { Face, Row, Rows } from '@daedalus/ui/components/home/rows'
import { LogBoard } from '@daedalus/ui/components/logs'
import { Changelog } from '@daedalus/ui/components/release-notes'
import { compareOf, LinkRow, ServiceHead, verdictOf } from '@daedalus/ui/components/service-head'
import { BarList, Chip, Columns, Dot, Facts, Section } from '@daedalus/ui/components/viz'
import { bytes, compact, ms, num, pct, since, until } from '@daedalus/ui/lib/format'
import type { NetworkData } from '@daedalus/ui/modules/network/data'
import { Globe } from 'lucide-react'
import { HomeNames } from './dns-names'

// Names at home: Pi-hole answers every device in the house, the server too.

type Dns = Extract<NetworkData, { tab: 'dns' }>
type Resolver = Dns['resolver']

/** The four ways a question ends. */
const ENDS = [
  { k: 'cached' as const, label: 'Remembered' },
  { k: 'forwarded' as const, label: 'Asked outside' },
  { k: 'local' as const, label: 'Your own names' },
  { k: 'blocked' as const, label: 'Blocked' },
]

export function ResolverView({
  d,
  lan,
  admin,
}: {
  d: Resolver
  lan: Dns['lan']
  admin: Dns['admin']
}) {
  const sum = d.answered.cached + d.answered.local + d.answered.forwarded + d.answered.blocked
  return (
    <>
      <ServiceHead
        logo="/icon-pihole.svg"
        name="Pi-hole"
        version={d.version}
        versionNote="the package of the system"
        verdict={verdictOf(d.gap)}
        compare={compareOf(d.gap, 'the package of the system')}
        lede="Answers every name asked at home"
      />
      <LinkRow
        links={[
          ...(admin === null ? [] : [{ label: 'Pi-hole', href: `${admin}/` }]),
          { label: 'Docs', href: 'https://docs.pi-hole.net/' },
          { label: 'GitHub', href: 'https://github.com/pi-hole/FTL' },
        ]}
      />
      <div className="flex flex-col gap-11">
        <div className={TWO}>
          <Section title="Names asked">
            <Hours d={d} />
          </Section>
          <Section title="Who answered">
            <BarList
              items={ENDS.map((s) => ({
                label: s.label,
                value: d.answered[s.k],
                display: `${num(d.answered[s.k])} · ${pct(sum === 0 ? 0 : (d.answered[s.k] / sum) * 100, 1)}`,
              }))}
              empty="Nothing was asked"
            />
            <p className="explain">
              Only "Asked outside" leaves the house. An address of your own is answered here, so it
              works also when the internet is away.
            </p>
          </Section>
        </div>
        <div className={TWO}>
          <Blocking d={d} />
          <Outside d={d} />
        </div>
        <HomeNames lan={lan} />
        <div className={TWO}>
          <Section title="Kinds of question">
            <BarList
              items={d.types.map((t) => ({
                label: KIND[t.label] === undefined ? t.label : `${KIND[t.label]} (${t.label})`,
                value: t.value,
                display: num(t.value),
              }))}
              empty="Nothing was asked"
            />
          </Section>
          <Section title="What it keeps">
            <Facts
              list
              rows={[
                { k: 'Questions kept', v: compact(d.store.queries) },
                {
                  k: 'The oldest',
                  v: d.store.sinceSeconds === null ? 'Not known' : since(d.store.sinceSeconds),
                },
                { k: 'They take', v: bytes(d.store.bytes) },
                {
                  k: 'Room for remembered names',
                  v:
                    d.cache.evicted === 0 ? (
                      'Enough'
                    ) : (
                      <span className="inline-flex items-center gap-2">
                        <Dot state="warn" />
                        {`Too small: ${num(d.cache.evicted)} were dropped`}
                      </span>
                    ),
                },
                { k: 'Devices asking now', v: num(d.clients.active) },
              ]}
            />
            <p className="explain">
              Every question, who asked it and when. It says much about the people at home, so only
              an administrator can open Pi-hole.
            </p>
          </Section>
        </div>
      </div>
      <Changelog gap={d.gap} />
      <LogBoard
        source={{ unit: 'pihole-ftl.service' }}
        title="What answers the names wrote"
        foot={
          <p className="explain">
            Its starts, its lists, the addresses it gave and trouble outside. Which names were asked
            is not here on purpose.
          </p>
        }
      />
    </>
  )
}

const KIND: Record<string, string> = {
  A: 'Address',
  AAAA: 'New address',
  PTR: 'Whose address',
  HTTPS: 'Web page',
  SRV: 'Where a service is',
  TXT: 'Text',
  SOA: 'Who decides',
  NS: 'Who answers',
  MX: 'Mail',
}

function Hours({ d }: { d: Resolver }) {
  const most = Math.max(0, ...d.history.map((h) => h.total))
  const last = d.history.at(-1)
  return (
    <Figure
      title={
        d.queries.perSecond === null ? 'In an hour' : `${num(d.queries.perSecond, 1)} a second now`
      }
      value={most === 0 ? undefined : `Peak ${num(most)} an hour`}
      from={d.history[0]?.label}
      to={last === undefined ? undefined : 'Now'}
    >
      <Columns
        points={d.history.map((h) => ({
          label: h.label,
          value: h.total,
          display: `${num(h.total)} asked, ${num(h.forwarded)} of them outside, ${num(h.blocked)} blocked`,
        }))}
        height={120}
        empty="Pi-hole gave no hours"
      />
    </Figure>
  )
}

function Blocking({ d }: { d: Resolver }) {
  return (
    <Section title="Ads and trackers">
      <Facts
        list
        rows={[
          {
            k: 'Blocking',
            v: (
              <span className="inline-flex items-center gap-2">
                <Dot state={d.blocking.on === null ? 'off' : d.blocking.on ? 'ok' : 'warn'} />
                {d.blocking.on === null
                  ? 'Not known'
                  : d.blocking.on
                    ? 'On'
                    : d.blocking.resumesIn === null
                      ? 'Off'
                      : `Off, on again in ${until(d.blocking.resumesIn)}`}
              </span>
            ),
          },
          { k: 'Names on the list', v: num(d.lists.gravity) },
          { k: 'Always allowed, by you', v: num(d.lists.allowed) },
          { k: 'Always blocked, by you', v: num(d.lists.denied) },
        ]}
      />
    </Section>
  )
}

function Outside({ d }: { d: Resolver }) {
  return (
    <Section title="Asked outside">
      <Rows label="Asked outside">
        {d.upstreams.map((u) => (
          <Row
            key={u.ip}
            face={<Face icon={Globe} />}
            name={u.ip}
            what={
              u.declared ? (
                `${num(u.count)} names`
              ) : (
                <span className="inline-flex items-center gap-2">
                  {`${num(u.count)} names`}
                  <Chip tone="warn">Not in the settings</Chip>
                </span>
              )
            }
            value={u.replyMs === null ? 'No answer yet' : ms(u.replyMs)}
          />
        ))}
      </Rows>
      <p className="explain">How long an answer takes. A name that is remembered takes no time.</p>
    </Section>
  )
}
