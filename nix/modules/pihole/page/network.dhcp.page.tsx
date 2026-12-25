import { Segmented } from '@daedalus/ui/components/controls'
import { Find, useCut } from '@daedalus/ui/components/cut'
import { TWO } from '@daedalus/ui/components/figure'
import { LogBoard } from '@daedalus/ui/components/logs'
import { PageState } from '@daedalus/ui/components/parts'
import { LinkRow, ServiceHead } from '@daedalus/ui/components/service-head'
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
import { Dot, Facts, Section } from '@daedalus/ui/components/viz'
import { cn } from '@daedalus/ui/lib/cn'
import { compact, DASH, num, since } from '@daedalus/ui/lib/format'
import type { NetworkData } from '@daedalus/ui/modules/network/data'
import { Lock } from 'lucide-react'
import { useState } from 'react'

// Server › Network › At home: every device that was ever on the network, and the addresses that the
// server gives them.

type Dhcp = Extract<NetworkData, { tab: 'dhcp' }>
type Device = Dhcp['devices'][number]

/** A device that asked for a name today is one that is switched on. */
const TODAY = 24 * 3600
const here = (d: Device) => d.lastSeenAgo !== null && d.lastSeenAgo < TODAY

export default function DhcpView({ data: d }: { data: Dhcp }) {
  const on = d.devices.filter(here).length
  return (
    <>
      <PageState>
        <span className="inline-flex items-center gap-2">
          <Dot state={d.dhcp.active ? 'ok' : 'warn'} />
          {d.dhcp.active
            ? `${num(on)} phones and computers were here today, of ${num(d.devices.length)} known`
            : 'Your home gives no addresses now'}
        </span>
      </PageState>
      <ServiceHead
        logo="/icon-pihole.svg"
        name="Pi-hole"
        version={d.version}
        versionNote="the package of the system"
        lede="Gives every phone and computer its address"
      />
      <LinkRow
        links={[
          ...(d.admin === null
            ? []
            : [{ label: 'Pi-hole, its addresses', href: `${d.admin}/settings-dhcp` }]),
          { label: 'Docs', href: 'https://docs.pi-hole.net/docker/DHCP/' },
        ]}
      />
      <div className="flex flex-col gap-11">
        <Devices d={d} />
        <div className={TWO}>
          <Given d={d} />
          <Asked d={d} />
        </div>
      </div>
      <LogBoard
        source={{ unit: 'pihole-ftl.service' }}
        title="What gives the addresses wrote"
        foot={
          <p className="explain">
            Every address that was given or refused is here, with the hardware address of what
            asked. The same program answers the names.
          </p>
        }
      />
    </>
  )
}

const GRID = cn(
  'grid items-center gap-x-6',
  'grid-cols-[minmax(0,1.5fr)_7.5rem_minmax(8.5rem,1fr)_6rem_6.5rem]',
  '@max-[44rem]/table:grid-cols-[minmax(0,1fr)_auto] @max-[44rem]/table:gap-x-3',
)
const WIDE = '@max-[44rem]/table:hidden'

type Show = 'all' | 'today' | 'fixed' | 'never'

function Devices({ d }: { d: Dhcp }) {
  const [q, setQ] = useState('')
  const [show, setShow] = useState<Show>('today')
  const by: Record<Show, Device[]> = {
    all: d.devices,
    today: d.devices.filter(here),
    fixed: d.devices.filter((x) => x.reserved),
    never: d.devices.filter((x) => x.lastSeenAgo === null),
  }
  const word = q.trim().toLowerCase()
  // A search looks at all of them: who types a name does not know which list it is in.
  const rows = (word === '' ? by[show] : d.devices)
    .filter((x) => `${x.name ?? ''} ${x.ip} ${x.mac}`.toLowerCase().includes(word))
    .sort((a, b) => (a.lastSeenAgo ?? 1e12) - (b.lastSeenAgo ?? 1e12))
  const { shown, more } = useCut(rows, 12, word !== '')
  return (
    <Section
      title="Phones and computers"
      aside={<Find value={q} onChange={setQ} label="Find a phone or computer" />}
    >
      <Segmented
        value={show}
        onChange={setShow}
        label="Which ones"
        className="mb-3.5 self-start"
        options={[
          { value: 'today', label: 'Today', count: by.today.length },
          { value: 'all', label: 'All', count: by.all.length },
          { value: 'fixed', label: 'Always the same address', count: by.fixed.length },
          ...(by.never.length > 0 || show === 'never'
            ? [{ value: 'never' as const, label: 'Never seen', count: by.never.length }]
            : []),
        ]}
      />
      <ul className={TABLE} aria-label="Phones and computers">
        <li className={cn(GRID, TABLE_HEAD)}>
          <span>Name</span>
          <span className={WIDE}>Address</span>
          <span className={WIDE}>Hardware address</span>
          <span className={cn(WIDE, 'text-right')}>Names asked</span>
          <span className="text-right">Seen</span>
        </li>
        {rows.length === 0 && <li className={TABLE_EMPTY}>Nothing like that</li>}
        {shown.map((x) => (
          <li key={x.mac} className={cn(GRID, TABLE_ROW)}>
            <span className="flex min-w-0 flex-col">
              <span className="flex min-w-0 items-center gap-2">
                <span
                  className={cn(CELL_NAME, x.name === null && 'font-normal text-muted-foreground')}
                >
                  {x.name?.replace(/\.lan$/, '') ?? 'No name'}
                </span>
                {x.reserved && (
                  <Lock
                    className="size-3.5 flex-none text-muted-foreground"
                    aria-label="Always the same address"
                  />
                )}
              </span>
              <span className={cn(CELL_SUB, 'hidden @max-[44rem]/table:block')}>
                {`${x.ip} · ${x.mac}`}
              </span>
            </span>
            <span className={cn(CELL_MONO, WIDE)}>{x.ip}</span>
            <span
              className={cn(CELL_MONO, WIDE)}
              title={
                x.knownForDays === null ? undefined : `First seen ${num(x.knownForDays)} days ago`
              }
            >
              {x.mac}
            </span>
            <span className={cn(CELL_QUIET, WIDE, 'text-right')}>
              {x.queries === 0 ? DASH : compact(x.queries)}
            </span>
            <span className={cn(CELL_QUIET, 'text-right')}>
              {x.lastSeenAgo === null ? 'Never' : since(x.lastSeenAgo)}
            </span>
          </li>
        ))}
      </ul>
      {more}
      <p className="explain">
        Everything at home asks this home for names, so everything that was ever switched on is
        here. A phone that hides its hardware address counts as a new phone or computer each time.
      </p>
    </Section>
  )
}

function Given({ d }: { d: Dhcp }) {
  const { dhcp } = d
  return (
    <Section title="Addresses it gives">
      <Facts
        list
        rows={[
          { k: 'From', v: dhcp.start },
          { k: 'To', v: dhcp.end },
          { k: 'For', v: dhcp.leaseTime },
          { k: 'Router', v: dhcp.router },
          {
            k: 'Always the same',
            v: dhcp.reservationsKnown
              ? `${num(dhcp.reservations.length)} kept`
              : 'Could not be read now',
          },
        ]}
      />
      <p className="explain">
        A phone or computer keeps the same address when something else has to find it. Those are in
        the site files, not in Pi-hole.
      </p>
    </Section>
  )
}

function Asked({ d }: { d: Dhcp }) {
  const c = d.dhcp.counters
  const watch = (n: number | null) =>
    n !== null && n > 0 ? (
      <span className="inline-flex items-center gap-2">
        <Dot state="warn" />
        {num(n)}
      </span>
    ) : (
      num(n)
    )
  return (
    <Section title="Since it started">
      <Facts
        list
        rows={[
          { k: 'Offered', v: num(c.offers) },
          { k: 'Taken', v: num(c.acks) },
          { k: 'Already in use', v: watch(c.declines) },
          { k: 'Refused', v: watch(c.nak) },
        ]}
      />
      <p className="explain">
        The last two are 0 when one program gives the addresses. More than that is most often a
        second one, such as a router that gives them too.
      </p>
    </Section>
  )
}
