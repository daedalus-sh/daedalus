import { TWO } from '@daedalus/ui/components/figure'
import { Face, Row, Rows } from '@daedalus/ui/components/home/rows'
import { LogBoard } from '@daedalus/ui/components/logs'
import { useNow } from '@daedalus/ui/components/poll'
import { Changelog } from '@daedalus/ui/components/release-notes'
import { useAddress } from '@daedalus/ui/components/server/addresses'
import { compareOf, LinkRow, ServiceHead, verdictOf } from '@daedalus/ui/components/service-head'
import {
  CELL_MONO,
  CELL_QUIET,
  TABLE,
  TABLE_EMPTY,
  TABLE_HEAD,
  TABLE_ROW_DENSE,
} from '@daedalus/ui/components/table'
import { Dot, Facts, Section } from '@daedalus/ui/components/viz'
import { cn } from '@daedalus/ui/lib/cn'
import { DASH, num, until } from '@daedalus/ui/lib/format'
import { dayOf, timeOf } from '@daedalus/ui/lib/home'
import { useSite } from '@daedalus/ui/lib/site-context'
import { Plug } from 'lucide-react'
import type { Inbound } from './network.wireguard.page'

// The way in for what is no web page: a name that leads to the house's own address, which the
// internet provider changes without a word.

type Ddns = Inbound['ddns']

export function DdnsView({ d }: { d: Ddns }) {
  return (
    <>
      <ServiceHead
        logo="/icon-cloudflare.svg"
        name="ddclient"
        version={d.version}
        versionNote="the package of the system"
        verdict={verdictOf(d.gap)}
        compare={compareOf(d.gap, 'the package of the system')}
        lede="Keeps the name on the house's address"
      />
      <LinkRow
        links={[
          { label: 'Cloudflare, where the name is', href: 'https://dash.cloudflare.com/' },
          { label: 'ddclient', href: 'https://github.com/ddclient/ddclient' },
        ]}
      />
      <div className="flex flex-col gap-11">
        <div className={TWO}>
          <TheName d={d} />
          <ComesIn d={d} />
        </div>
        <History d={d} />
      </div>
      <Changelog gap={d.gap} />
      <LogBoard
        source={{ unit: 'ddclient.service' }}
        title="What keeps the name wrote"
        foot={<p className="explain">When nothing changed, it writes nothing.</p>}
      />
    </>
  )
}

function TheName({ d }: { d: Ddns }) {
  const site = useSite()
  const known = d.resolved !== null && d.actual !== null
  const right = known && d.resolved === d.actual
  const missed = d.lookupFailures
  return (
    <Section title={d.host}>
      <Facts
        list
        rows={[
          {
            k: 'Leads here',
            v: (
              <span className="inline-flex items-center gap-2">
                <Dot state={!known ? 'off' : right ? 'ok' : 'bad'} />
                {!known ? 'Not known' : right ? 'Yes' : 'No, to an old address'}
              </span>
            ),
          },
          { k: 'The name leads to', v: d.resolved ?? 'Not known' },
          { k: 'The house is at', v: d.actual ?? 'Not known' },
          {
            k: 'Looked at every',
            v: d.intervalSeconds === null ? 'Not known' : until(d.intervalSeconds),
          },
          { k: 'Next look', v: <Next at={d.nextRunAt} /> },
          { k: 'The world sees a change within', v: until(d.ttl) },
          {
            k: 'Could not find the address',
            v:
              missed.month === null
                ? 'Not known'
                : missed.month === 0
                  ? 'Never in 30 days'
                  : `${num(missed.month)} times in 30 days, ${num(missed.week)} in 7, ${num(missed.day)} today`,
          },
        ]}
      />
      <p className="explain">
        {`The name is asked of 1.1.1.1, because inside the house every address of ${site.baseDomain} leads to the server directly. When the address cannot be found, nothing is changed until the next look. `}
        {d.monitored ? 'If that goes on, a mail tells you.' : 'No alert tells you of it.'}
      </p>
    </Section>
  )
}

function ComesIn({ d }: { d: Ddns }) {
  const who = useAddress()
  return (
    <Section title="What comes in this way">
      {d.needs.length === 0 ? (
        <p className="m-0 text-muted-foreground text-ui">Nothing. No port needs to be open.</p>
      ) : (
        <Rows label="What comes in this way">
          {d.needs.map((n) => {
            const owner = who(n.name === 'wireguard' ? 'wg-easy' : n.name).owner
            return (
              <Row
                key={n.name}
                face={<Face owner={owner} icon={Plug} />}
                name={owner?.name ?? n.name}
                what={n.proto.toUpperCase()}
                value={`Port ${String(n.port)}`}
              />
            )
          })}
        </Rows>
      )}
      <div className="explain">
        <p className="m-0">
          The router must let these ports in: that list is in the router, not here. Everything else
          comes over Cloudflare.
        </p>
        {d.needs.map((n) => (
          <p key={n.name} className="m-0 mt-2">{`${n.name}: ${n.note}`}</p>
        ))}
      </div>
    </Section>
  )
}

const GRID =
  'grid items-center gap-x-6 grid-cols-[minmax(8.5rem,1fr)_minmax(0,1fr)_5rem] max-rail:gap-x-3'

function History({ d }: { d: Ddns }) {
  const now = useNow(true) ?? Date.now()
  return (
    <Section title="Addresses the house had">
      <ul className={TABLE} aria-label="Addresses the house had">
        <li className={cn(GRID, TABLE_HEAD)}>
          <span>Address</span>
          <span>For</span>
          <span className="text-right">Since</span>
        </li>
        {d.history.length === 0 && (
          <li className={TABLE_EMPTY}>
            {d.logState === 'disabled'
              ? 'Logs are not kept, so this is not known'
              : d.logState === 'unavailable'
                ? 'This could not be read now'
                : 'It did not change in 30 days'}
          </li>
        )}
        {d.history.map((h) => (
          <li key={h.at} className={cn(GRID, TABLE_ROW_DENSE)}>
            <span className={cn(CELL_MONO, h.heldDays === null && 'text-foreground')}>{h.ip}</span>
            <span className={CELL_QUIET}>
              {h.heldDays === null
                ? 'Now'
                : `${num(h.heldDays)} ${h.heldDays === 1 ? 'day' : 'days'}`}
            </span>
            <span
              className={cn(CELL_QUIET, 'text-right')}
              title={`${dayOf(h.at / 1000, now)}, ${timeOf(h.at / 1000)}`}
            >
              {dayOf(h.at / 1000, now)}
            </span>
          </li>
        ))}
      </ul>
      <p className="explain">
        The last 30 days: that is how long logs are kept. A change comes most often at night, when
        the connection is new.
      </p>
    </Section>
  )
}

/** Counts down to the next look. A little late is "now". */
function Next({ at }: { at: number | null }) {
  const now = useNow(true)
  if (at === null) return <>Not known</>
  if (now === null) return <>{DASH}</>
  const left = Math.max(0, Math.round((at - now) / 1000))
  return (
    <>
      {left === 0
        ? 'Now'
        : `In ${String(Math.floor(left / 60))}:${String(left % 60).padStart(2, '0')}`}
    </>
  )
}
