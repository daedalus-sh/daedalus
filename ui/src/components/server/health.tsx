import { TriangleAlert } from 'lucide-react'
import type { Broke } from '../../host/controller/generated'
import { badly, howLong, monthOf, nameOf } from '../../lib/broke'
import { num, pct } from '../../lib/format'
import { dayOf, ownerTo, timeOf } from '../../lib/home'
import { ProblemBox } from '../home/problems'
import { useVerdict } from '../home/reads'
import { AllLink, Face, NoRows, Row, Rows } from '../home/rows'
import { PlacePage } from '../parts'
import { useNow } from '../poll'
import { useModules } from '../tab-status'
import { AXIS, EMPTY } from '../tokens'
import { Days, Dot, Section } from '../viz'
import { ownerOf } from './addresses'
import { Level } from './level'
import { MadeOf } from './made-of'
import { amount, page } from './overview'
import { useBroke, useHost, useMemory } from './reads'
import { VerdictLine } from './verdict-line'

// How the server is: what is wrong now, its four figures over a day, and the month behind it.

export function HealthNow() {
  const verdict = useVerdict().value
  return (
    <PlacePage page="/computers/home/health" state={<VerdictLine />}>
      <MadeOf of="health" />
      <div className="flex flex-col gap-11">
        {verdict !== null && verdict.home.concerns.length > 0 && <ProblemBox verdict={verdict} />}
        <Vitals />
        <Section
          title="Last 30 days"
          place="computers/home/health#Last 30 days"
          aside={
            <AllLink to={{ to: '/computers/home/$page', params: { page: 'history' } }}>
              What went wrong
            </AllLink>
          }
        >
          <Month />
        </Section>
      </div>
    </PlacePage>
  )
}

const DAY = 86_400

function Vitals() {
  const host = useHost().value
  const memory = useMemory().value
  const { value } = useBroke()
  const day = value?.machine ?? null
  const lines = <K extends keyof NonNullable<Broke['machine']>>(k: K) =>
    value === null ? null : (day?.[k] ?? [])
  const hot = host === null ? null : Math.max(0, ...host.temps.map((t) => t.value))
  const line = (day?.network ?? []).at(-1)
  const common = { from: '24 hours ago', span: DAY }
  return (
    <Section
      title="Your home"
      place="computers/home/health#Your home"
      aside={<AllLink to={page('system', 'host')}>All figures</AllLink>}
    >
      <div className="grid grid-cols-4 gap-x-8 gap-y-7 @max-[56rem]/page:grid-cols-2 max-rail:gap-x-4!">
        <Level
          {...common}
          title="Heat"
          now={hot === null || hot === 0 ? '–' : `${hot.toFixed(0)}°`}
          values={lines('heat')}
          say={(v) => `${v.toFixed(0)}°`}
        />
        <Level
          {...common}
          title="Processor"
          now={host === null ? '–' : pct(host.cpuPct)}
          values={lines('cpu')}
          say={(v) => `${v.toFixed(0)}%`}
        />
        <Level
          {...common}
          title="Memory"
          now={memory === null ? '–' : amount(memory.used, memory.total)}
          values={lines('memory')}
          say={(v) => `${num(v / 2 ** 30)} GB`}
        />
        <Level
          {...common}
          title="Network"
          now={line == null ? '–' : mbit(line)}
          values={lines('network')}
          say={mbit}
        />
      </div>
    </Section>
  )
}
const mbit = (v: number): string => `${num(v, v < 10 ? 1 : 0)} Mbps`

/** Thirty days in a row, and on how many something broke. */
export function Month() {
  const { value, failed } = useBroke()
  const now = useNow(true) ?? Date.now()
  if (value === null || value.times === null)
    return <NoRows failed={failed || value !== null} n={1} />
  const month = monthOf(value.times, now)
  const off = month.filter((d) => d.times.length > 0).length
  return (
    <>
      <Days
        days={month.map((d) => ({
          label: dayOf(d.at / 1000, now),
          state: d.times.length === 0 ? 'ok' : d.times.some((t) => badly(t, now)) ? 'bad' : 'warn',
          note:
            d.times.length === 0 ? 'nothing broke' : [...new Set(d.times.map(nameOf))].join(', '),
        }))}
      />
      <p className={AXIS}>
        <span>{dayOf((month[0]?.at ?? now) / 1000, now)}</span>
        <span>
          {off === 0 ? 'Nothing broke in 30 days' : `Something broke on ${num(off)} of 30 days`}
        </span>
        <span>Today</span>
      </p>
    </>
  )
}

export function HealthHistory() {
  const modules = useModules()
  const { value, failed } = useBroke()
  const now = useNow(true) ?? Date.now()
  const times = value?.times ?? null
  return (
    <PlacePage page="/computers/home/history" state={<VerdictLine />}>
      <MadeOf of="health" />
      <div className="flex flex-col gap-11">
        <Section title="Last 30 days" place="computers/home/health/history#Last 30 days">
          <Month />
        </Section>
        <Section title="What went wrong" place="computers/home/health/history#What went wrong">
          {times === null ? (
            <NoRows failed={failed || value !== null} n={4} />
          ) : times.length === 0 ? (
            <p className={EMPTY}>Every address answered all the time.</p>
          ) : (
            <Rows label="What went wrong">
              {times.map((t) => (
                <Row
                  key={`${t.name} ${String(t.from)}`}
                  to={ownerTo(t.owner, modules)}
                  face={<Face owner={ownerOf(t.name, t.owner)} icon={TriangleAlert} />}
                  name={nameOf(t)}
                  what={howLong(t, now)}
                  value={
                    <>
                      <Dot state={t.to === null || badly(t, now) ? 'bad' : 'warn'} />
                      {`${dayOf(t.from, now)}, ${timeOf(t.from)}`}
                    </>
                  }
                />
              ))}
            </Rows>
          )}
        </Section>
      </div>
    </PlacePage>
  )
}
