import { useCut } from '@daedalus/ui/components/cut'
import { Daily, TWO } from '@daedalus/ui/components/figure'
import { LogBoard } from '@daedalus/ui/components/logs'
import { Changelog } from '@daedalus/ui/components/release-notes'
import { compareOf, LinkRow, ServiceHead, verdictOf } from '@daedalus/ui/components/service-head'
import {
  CELL_MONO,
  CELL_NAME,
  CELL_QUIET,
  CELL_SUB,
  TABLE,
  TABLE_EMPTY,
  TABLE_HEAD,
  TABLE_ROW,
} from '@daedalus/ui/components/table'
import { Chip, Dot, Facts, Section } from '@daedalus/ui/components/viz'
import { cn } from '@daedalus/ui/lib/cn'
import { bytes, DASH, num, since } from '@daedalus/ui/lib/format'
import type { Inbound } from './network.wireguard.page'

// The way back into the house for the family's own devices. Every key is listed, also one that was
// never used: it is a way in that somebody was given.

type Vpn = Inbound['wireguard']

export function WireguardView({ d }: { d: Vpn }) {
  const { counts } = d
  const unused = d.peers.filter((p) => p.handshakeAgo === null).length
  return (
    <>
      <ServiceHead
        logo="/icon-wireguard.svg"
        name="WireGuard"
        version={d.version}
        versionNote="wg-easy, from its image"
        verdict={verdictOf(d.gap)}
        compare={compareOf(d.gap, 'its image')}
        lede="The VPN into the house"
      />
      <LinkRow
        links={[
          ...(d.url === null ? [] : [{ label: 'wg-easy', href: d.url }]),
          { label: 'WireGuard', href: 'https://www.wireguard.com/' },
          { label: 'GitHub', href: 'https://github.com/wg-easy/wg-easy' },
        ]}
      />
      <div className="flex flex-col gap-11">
        <div className={TWO}>
          <Section title="Away from home">
            <Daily
              title="Connected at once"
              days={d.daily.map((x) => ({ date: x.date, value: x.peers }))}
              empty="Nothing was measured yet"
            />
          </Section>
          <Section title="Who may come in">
            <Facts
              list
              rows={[
                {
                  k: 'Connected now',
                  v: (
                    <span className="inline-flex items-center gap-2">
                      <Dot state={(counts.connected ?? 0) > 0 ? 'ok' : 'off'} />
                      {num(counts.connected)}
                    </span>
                  ),
                },
                { k: 'Keys', v: num(counts.configured) },
                { k: 'Turned on', v: num(counts.enabled) },
                { k: 'Never used', v: num(unused) },
              ]}
            />
            <p className="explain">
              The router lets this one in (UDP 51820). It does not answer anybody without a key. A
              phone that sleeps counts as away.
            </p>
          </Section>
        </div>
        <Keys d={d} />
      </div>
      <Changelog gap={d.gap} />
      <LogBoard source={{ container: 'wg-easy' }} title="What runs the VPN wrote" />
    </>
  )
}

const GRID = cn(
  'grid items-center gap-x-6',
  'grid-cols-[minmax(0,1.6fr)_7rem_6rem_6rem_7rem]',
  '@max-[44rem]/table:grid-cols-[minmax(0,1fr)_auto] @max-[44rem]/table:gap-x-3',
)
const WIDE = '@max-[44rem]/table:hidden'

function Keys({ d }: { d: Vpn }) {
  // Those that were here last stand first, as they are read; those never used come after.
  const { shown, more } = useCut(d.peers, 12)
  return (
    <Section title="Every key">
      <ul className={TABLE} aria-label="Every key">
        <li className={cn(GRID, TABLE_HEAD)}>
          <span>Device</span>
          <span className={WIDE}>Address</span>
          <span className={cn(WIDE, 'text-right')}>Sent by it</span>
          <span className={cn(WIDE, 'text-right')}>Sent to it</span>
          <span className="text-right">Last here</span>
        </li>
        {d.peers.length === 0 && <li className={TABLE_EMPTY}>No device has a key</li>}
        {shown.map((p) => (
          <li key={p.name} className={cn(GRID, TABLE_ROW)}>
            <span className="flex min-w-0 flex-col">
              <span className="flex min-w-0 items-center gap-2">
                <span className={CELL_NAME} title={p.name}>
                  {p.name}
                </span>
                {!p.enabled && <Chip>Turned off</Chip>}
              </span>
              <span className={cn(CELL_SUB, 'hidden @max-[44rem]/table:block')}>
                {[p.ipv4 ?? DASH, ...(p.rx + p.tx > 0 ? [bytes(p.rx + p.tx)] : [])].join(' · ')}
              </span>
            </span>
            <span className={cn(CELL_MONO, WIDE)}>{p.ipv4 ?? DASH}</span>
            <span className={cn(CELL_QUIET, WIDE, 'text-right')}>
              {p.rx === 0 ? DASH : bytes(p.rx)}
            </span>
            <span className={cn(CELL_QUIET, WIDE, 'text-right')}>
              {p.tx === 0 ? DASH : bytes(p.tx)}
            </span>
            <span className={cn(CELL_QUIET, 'text-right')}>
              {p.handshakeAgo === null ? 'Never' : since(p.handshakeAgo)}
            </span>
          </li>
        ))}
      </ul>
      {more}
      <p className="explain">Counted since the VPN last started, so "never" is since then too.</p>
    </Section>
  )
}
