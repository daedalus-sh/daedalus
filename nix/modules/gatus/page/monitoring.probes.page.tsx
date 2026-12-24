import { Find, useCut } from '@daedalus/ui/components/cut'
import { TWO } from '@daedalus/ui/components/figure'
import { useVerdict } from '@daedalus/ui/components/home/reads'
import { Face, NoRows, Row, Rows } from '@daedalus/ui/components/home/rows'
import { LogBoard } from '@daedalus/ui/components/logs'
import { PageState } from '@daedalus/ui/components/parts'
import { useNow } from '@daedalus/ui/components/poll'
import { Changelog } from '@daedalus/ui/components/release-notes'
import { ownerOf, useAddress } from '@daedalus/ui/components/server/addresses'
import { useBroke } from '@daedalus/ui/components/server/reads'
import {
  compareOf,
  Open,
  ServiceHead,
  SOURCE_NOTE,
  verdictOf,
} from '@daedalus/ui/components/service-head'
import {
  CELL_NAME,
  CELL_QUIET,
  CELL_SUB,
  TABLE,
  TABLE_EMPTY,
  TABLE_HEAD,
  TABLE_ROW,
} from '@daedalus/ui/components/table'
import { BarList, Days, Dot, Section } from '@daedalus/ui/components/viz'
import type { AddressDays } from '@daedalus/ui/host/controller/generated'
import { called, calledOf } from '@daedalus/ui/lib/called'
import { cn } from '@daedalus/ui/lib/cn'
import { num, pct } from '@daedalus/ui/lib/format'
import { dayOf } from '@daedalus/ui/lib/home'
import { useSite } from '@daedalus/ui/lib/site-context'
import type { MonitoringData } from '@daedalus/ui/modules/monitoring/data'
import { Globe, Lock } from 'lucide-react'
import { useState } from 'react'

// Server › Health › Is it up: every address, asked from outside each minute, over thirty days.

type Probes = Extract<MonitoringData, { tab: 'probes' }>

export default function ProbesView({ data: d }: { data: Probes }) {
  const site = useSite()
  const wanted = useWanted()
  const bad = d.failing.filter(wanted)
  const all = (d.up ?? 0) + (d.down ?? 0)
  const days = d.cert.days
  return (
    <>
      <PageState>
        <span className="inline-flex items-center gap-2">
          <Dot state={d.up === null ? 'off' : bad.length > 0 ? 'bad' : 'ok'} />
          {d.up === null
            ? 'What answers could not be read now'
            : d.failing.length === 0
              ? `All ${num(all)} addresses answer`
              : `${num(d.up)} of ${num(all)} addresses answer`}
          {d.uptime24h !== null && `, ${pct(d.uptime24h, 2)} of the time in a day`}
        </span>
      </PageState>
      <ServiceHead
        logo="/icon-gatus.svg"
        name="Gatus"
        version={d.running.version}
        versionNote={SOURCE_NOTE[d.running.source]}
        verdict={verdictOf(d.gap)}
        compare={compareOf(d.gap, 'its image: Gatus does not say its own version')}
        lede="Asks every address if it answers"
        // `status`, not `gatus`: the address is not called after the service.
        actions={<Open name="Gatus" host="status" />}
      />
      <div className="flex flex-col gap-11">
        {d.failing.length > 0 && (
          <Section title="Not answering">
            <Rows label="Not answering">
              {d.failing.map((name) => (
                <Failing key={name} name={name} bad={wanted(name)} />
              ))}
            </Rows>
            <p className="explain">
              Asked each minute from outside, through the web door and the sign-in, as a visitor
              would. One missed answer is often only a slow first connection, so nothing turns red
              before three minutes of silence.
            </p>
          </Section>
        )}
        <Addresses failing={d.failing} wanted={wanted} />
        <div className={TWO}>
          <Section title="Worst this week">
            <BarList
              items={d.worst
                // One that is away now stands above, and would make every other bar nothing.
                .filter((w) => w.uptime < 100 && !d.failing.includes(w.name))
                .map((w) => ({
                  label: called(w.name),
                  value: 100 - w.uptime,
                  display: `${pct(100 - w.uptime, 2)} missed`,
                }))}
              empty="Every address answered every time"
            />
          </Section>
          <Section title="Slowest to answer">
            <BarList
              items={d.slowest.map((s) => ({
                ...s,
                label: called(s.label),
                display: `${(s.value * 1000).toFixed(0)} ms`,
              }))}
              empty="Nothing was measured"
            />
            <p className="explain">
              The last answer, with the certificate, the web door and the sign-in in it, not the app
              alone.
            </p>
          </Section>
        </div>
        <Section title="Certificate">
          <Rows label="Certificate">
            <Row
              face={<Face icon={Lock} />}
              name={`*.${site.baseDomain}`}
              what="One for every address. It renews by itself 30 days before it ends"
              {...(d.cert.host === null ? {} : { more: `Read from ${d.cert.host}` })}
              value={
                <>
                  {days !== null && days < 28 && <Dot state={days < 14 ? 'bad' : 'warn'} />}
                  {days === null ? 'Not known' : `${num(Math.floor(days))} days left`}
                </>
              }
            />
          </Rows>
          <p className="explain">
            Fewer than 30 days means that it was not renewed. The certificate is one file and is in
            no copy: it is asked for again, a few times a week at most.
          </p>
        </Section>
      </div>
      <Changelog gap={d.gap} />
      <LogBoard
        source={{ container: 'gatus' }}
        title="What asks every address wrote"
        foot={
          <p className="explain">
            Gatus reads the sign-in's description when it starts and stops if there is none, so it
            waits for Pocket ID.
          </p>
        }
      />
    </>
  )
}

/** Whether an address that does not answer needs somebody: the controller says, not this list. */
function useWanted(): (name: string) => boolean {
  const concerns = useVerdict().value?.home.concerns
  const who = useAddress()
  return (name) => {
    const id = who(name).owner?.id
    return (
      concerns?.some((c) => c.name === name || (id !== undefined && c.owner?.id === id)) ?? true
    )
  }
}

function Failing({ name, bad }: { name: string; bad: boolean }) {
  const { owner } = useAddress()(name)
  return (
    <Row
      face={<Face owner={owner} icon={Globe} />}
      name={calledOf(name, owner)}
      what={bad ? 'It should answer' : 'Nothing to do: its computer is off, or it has just stopped'}
      value={
        <>
          <Dot state={bad ? 'bad' : 'off'} />
          No answer
        </>
      }
    />
  )
}

const GRID = cn(
  'grid items-center gap-x-6',
  'grid-cols-[minmax(0,1fr)_170px_6rem_7rem]',
  '@max-[40rem]/table:grid-cols-[minmax(0,1fr)_auto] @max-[40rem]/table:gap-x-3',
)
const MID = '@max-[40rem]/table:hidden'

const known = (days: AddressDays['days']) => days.filter((x) => x !== null)
/** The share of all its answers over the days it was asked. */
const share = (a: AddressDays): number => {
  const d = known(a.days)
  return d.length === 0 ? 1 : d.reduce((n, x) => n + x, 0) / d.length
}

/** One nobody asks any more: it was removed, or has another name now. */
const gone = (a: AddressDays): boolean => a.days.at(-1) === null

function Addresses({ failing, wanted }: { failing: string[]; wanted: (name: string) => boolean }) {
  const { value, failed } = useBroke()
  const now = useNow(true) ?? Date.now()
  const who = useAddress()
  const [q, setQ] = useState('')
  const down = new Set(failing)
  const rows = (value?.addresses ?? [])
    .filter((a) => `${a.name} ${called(a.name)}`.toLowerCase().includes(q.trim().toLowerCase()))
    .sort(
      (a, b) =>
        Number(down.has(b.name)) - Number(down.has(a.name)) ||
        Number(gone(a)) - Number(gone(b)) ||
        share(a) - share(b) ||
        a.name.localeCompare(b.name),
    )
  const { shown, more } = useCut(rows, 12, q !== '')
  return (
    <Section
      title="Every address"
      aside={<Find value={q} onChange={setQ} label="Find an address" />}
    >
      {value === null || value.addresses === null ? (
        <NoRows failed={failed || value !== null} n={6} />
      ) : (
        <>
          <ul className={TABLE} aria-label="Every address">
            <li className={cn(GRID, TABLE_HEAD)}>
              <span>Address</span>
              <span className={MID}>30 days</span>
              <span className={cn(MID, 'text-right')}>Answered</span>
              <span className="@max-[40rem]/table:text-right">Now</span>
            </li>
            {rows.length === 0 && <li className={TABLE_EMPTY}>No address is called that.</li>}
            {shown.map((a) => {
              const off = down.has(a.name)
              const owner = ownerOf(a.name, a.owner ?? who(a.name).owner)
              const answered = pct(share(a) * 100, share(a) === 1 ? 0 : 2)
              return (
                <li key={a.name} className={cn(GRID, TABLE_ROW)}>
                  <span className="flex min-w-0 items-center gap-3">
                    <Face owner={owner} icon={Globe} size={26} />
                    <span className="min-w-0">
                      <span className={cn(CELL_NAME, 'block')} title={a.name}>
                        {calledOf(a.name, owner)}
                      </span>
                      <span className={cn(CELL_SUB, 'hidden @max-[40rem]/table:block')}>
                        {`Answered ${answered} in 30 days`}
                      </span>
                    </span>
                  </span>
                  <span className={MID}>
                    <Days
                      inline
                      days={a.days.map((x, i) => ({
                        label: dayOf(now / 1000 - (a.days.length - 1 - i) * 86_400, now),
                        // One check of the 1,440 of a day is a blink.
                        state: x === null ? 'none' : x >= 0.995 ? 'ok' : x >= 0.95 ? 'warn' : 'bad',
                        note:
                          x === null ? 'not asked' : `answered ${pct(x * 100, x === 1 ? 0 : 1)}`,
                      }))}
                    />
                  </span>
                  <span className={cn(CELL_QUIET, MID, 'text-right')}>{answered}</span>
                  <span className="inline-flex items-center gap-2 text-muted-foreground text-ui @max-[40rem]/table:justify-end">
                    {off ? (
                      <>
                        <Dot state={wanted(a.name) ? 'bad' : 'off'} />
                        No answer
                      </>
                    ) : gone(a) ? (
                      'Not watched now'
                    ) : (
                      'Answers'
                    )}
                  </span>
                </li>
              )
            })}
          </ul>
          {more}
        </>
      )}
      <p className="explain">
        Each block is a day: grey when it answered, yellow when it missed some, red when it was away
        for more than an hour of it.
      </p>
    </Section>
  )
}
