import {
  AppWindow,
  AtSign,
  Gauge,
  KeyRound,
  type LucideIcon,
  MonitorSmartphone,
  Router,
} from 'lucide-react'
import { Level, THREE, TWO } from '../../../components/figure'
import { Face, Row, Rows } from '../../../components/home/rows'
import { LogBoard, type LogNeighbour } from '../../../components/logs'
import { OutIcon } from '../../../components/out-icon'
import { PageState } from '../../../components/parts'
import { MONO } from '../../../components/tokens'
import { Dot, Facts, Section } from '../../../components/viz'
import { cn } from '../../../lib/cn'
import { bytes, compact, DASH, num } from '../../../lib/format'
import { dated } from '../../../lib/home'
import type { NetworkData } from '../data'
import { AskedNames, Movers } from './general-tables'
import { House, useProxy, useVpn } from './house'

export type General = Extract<NetworkData, { tab: 'general' }>

const OUT =
  'relative font-medium text-muted-foreground no-underline before:absolute before:-inset-x-2 before:-inset-y-3 hover:text-foreground hover:no-underline'

/** Under a thousandth of a second at home, single digits to the internet: decimals or nothing. */
const rtt = (v: number | null) => (v === null ? DASH : `${num(v, v < 10 ? 1 : 0)} ms`)
const mbps = (v: number | null) => (v === null ? DASH : `${num(v, v < 10 ? 1 : 0)} Mbps`)

/**
 * The network at home: who can come in, what crosses the cable and what the line can carry. What is
 * used and what the line can carry stand apart: a film to the TV fills the cable and never leaves home.
 */
export function GeneralView({ data }: { data: General }) {
  const { wire, line, hops, services } = data
  const gateway = hops.find((h) => h.id === 'gateway')
  const internet = hops.find((h) => h.id === 'internet')
  const off = gateway?.up === false ? 'router' : internet?.up === false ? 'internet' : null
  return (
    <>
      <PageState>
        <span className="inline-flex items-center gap-2">
          <Dot state={off === null ? (internet?.up == null ? 'off' : 'ok') : 'bad'} />
          {off === 'router'
            ? 'The router does not answer'
            : off === 'internet'
              ? 'No internet, the router answers'
              : internet?.up == null
                ? 'The connection was not read lately'
                : `Connected${line.down === null ? '' : `, ${mbps(line.down)}`}`}
        </span>
      </PageState>

      <House />

      <Places data={data} />

      <Section
        title="What the line can carry"
        aside={
          line.url === null ? (
            'Measured every hour'
          ) : (
            <a href={line.url} target="_blank" rel="noreferrer" className={OUT}>
              Measured every hour in MySpeed <OutIcon />
            </a>
          )
        }
        className="mt-11"
      >
        <div className={THREE}>
          <Level title="Down" values={line.downHistory} hours={168} show={mbps} />
          <Level title="Up" values={line.upHistory} hours={168} show={mbps} />
          <Level title="Delay" values={line.pingHistory} hours={168} show={rtt} />
        </div>
      </Section>

      <Section
        title="What crosses the cable"
        aside={wire.linkMbps === null ? undefined : `It can carry ${mbps(wire.linkMbps)}`}
        className="mt-11"
      >
        <p className="explain m-0 max-w-[72ch] text-pretty text-muted-foreground text-note">
          Everything your home sends and receives. Most of it stays at home: a film to the TV fills
          the cable and never leaves the house, so this can be more than the line carries.
        </p>
        <div className={TWO}>
          <div>
            <Level
              title={`Received, ${bytes(wire.inDay)} in a day`}
              values={wire.inHistory}
              hours={24}
              show={mbps}
            />
          </div>
          <div>
            <Level
              title={`Sent, ${bytes(wire.outDay)} in a day`}
              values={wire.outHistory}
              hours={24}
              show={mbps}
            />
          </div>
        </div>
      </Section>

      <div className={`${TWO} mt-11`}>
        <Movers rows={services} />
        <AskedNames dns={data.dns} />
      </div>

      <TheRouter data={data} />

      <LogBoard
        source={{ container: 'myspeed' }}
        title="What the hourly speed test wrote"
        neighbours={READERS}
      />
    </>
  )
}

const at = (tab: string) => ({
  to: '/c/$category' as const,
  params: { category: 'network' },
  search: { tab },
})

/** Where the rest of the network is, each with its figure of today. */
function Places({ data }: { data: General }) {
  const proxy = useProxy().value
  const vpn = useVpn().value
  const rows: [LucideIcon, string, string, string | null, ReturnType<typeof at>][] = [
    [
      AppWindow,
      'Addresses',
      'What answers, for whom, and its requests',
      proxy === null ? null : num(proxy.routes.length),
      at('proxy'),
    ],
    [
      MonitorSmartphone,
      'Phones and computers',
      'Everything that has an address at home',
      null,
      at('dhcp'),
    ],
    [
      AtSign,
      'Names',
      'Who answers a name, and what is blocked',
      `${compact(data.dns.queries)} a day`,
      at('dns'),
    ],
    [
      KeyRound,
      'Coming in',
      'WireGuard, Cloudflare and the home address',
      vpn === null ? null : `${num(vpn.wireguard.counts.connected)} connected`,
      at('wireguard'),
    ],
    [Gauge, 'Going out', 'The rented exits and what leaves by them', null, at('outbound')],
  ]
  return (
    <Section title="Where things are" className="mt-11">
      <Rows label="Where things are">
        {rows.map(([icon, name, what, value, to]) => (
          <Row
            key={name}
            to={to}
            face={<Face icon={icon} />}
            name={name}
            what={what}
            value={value}
          />
        ))}
      </Rows>
    </Section>
  )
}

function TheRouter({ data }: { data: General }) {
  const { router, hops } = data
  return (
    <Section
      title="The router"
      className="mt-11"
      aside={
        <a href={router.adminUrl} target="_blank" rel="noreferrer" className={OUT}>
          Its own page <OutIcon />
        </a>
      }
    >
      <div className={TWO}>
        <div className="flex items-start gap-5">
          <img
            className="h-20 w-[130px] flex-none object-cover"
            src="/router-axe75.webp"
            alt=""
            width={150}
            height={150}
          />
          <div className="min-w-0 flex-1">
            <b className="block text-state">{router.model ?? 'It did not answer'}</b>
            <span className="block text-muted-foreground text-ui">{router.product}</span>
            <span className="mt-1 inline-flex items-center gap-2 text-muted-foreground text-ui">
              <Router className="size-4" aria-hidden="true" />
              {router.firmware === null
                ? 'Its version is not known'
                : `Version ${router.firmware}${router.built === null ? '' : `, of ${dated(router.built.slice(0, 10))}`}`}
            </span>
          </div>
        </div>
        <Facts
          list
          rows={[
            {
              k: 'Home address',
              v:
                router.wan === null ? (
                  <span className="text-warning-ink">{router.wanError ?? 'Not known'}</span>
                ) : (
                  <span className={MONO}>{router.wan}</span>
                ),
            },
            { k: 'Your home', v: <span className={MONO}>{router.lan}</span> },
            { k: 'The router', v: <span className={MONO}>{router.gateway}</span> },
            ...hops.map((h) => ({
              k:
                h.id === 'internet'
                  ? 'To the internet'
                  : `To ${h.label.charAt(0).toLowerCase()}${h.label.slice(1)}`,
              v: (
                <span className="inline-flex items-center gap-2">
                  {h.up !== true && <Dot state={h.up === null ? 'off' : 'bad'} />}
                  {h.up === false ? 'No answer' : rtt(h.rttMs)}
                </span>
              ),
            })),
            ...(router.hardware === null ? [] : [{ k: 'Hardware', v: router.hardware }]),
          ]}
        />
      </div>
      <div className={cn(hops.length > 2 ? THREE : TWO, 'mt-11')}>
        {hops.map((h) => (
          <Level
            key={h.id}
            title={h.id === 'internet' ? 'Answers from the internet' : 'Answers from the router'}
            values={h.history}
            hours={6}
            show={rtt}
          />
        ))}
      </div>
    </Section>
  )
}

/** What measures this page: a figure that stopped moving looks like a quiet network, and only these say. */
const READERS: readonly LogNeighbour[] = [
  {
    source: { unit: 'host-liveness-exporter.service' },
    label: 'Connection check',
    role: 'asks the router and the internet every minute',
    note: 'It also counts what every app sends and receives.',
  },
  {
    source: { container: 'node-exporter' },
    label: 'Cable counter',
    role: 'counts what crosses the cable',
    note: 'It sees the whole cable: what stays at home and what leaves.',
  },
]
