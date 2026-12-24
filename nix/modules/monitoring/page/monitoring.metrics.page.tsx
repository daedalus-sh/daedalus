import { Level, TWO } from '@daedalus/ui/components/figure'
import { Face, Row, Rows } from '@daedalus/ui/components/home/rows'
import { LogBoard } from '@daedalus/ui/components/logs'
import { PageState } from '@daedalus/ui/components/parts'
import { Changelog } from '@daedalus/ui/components/release-notes'
import { useAddress } from '@daedalus/ui/components/server/addresses'
import { compareOf, Open, ServiceHead, verdictOf } from '@daedalus/ui/components/service-head'
import { BarList, Dot, Facts, Section } from '@daedalus/ui/components/viz'
import { called } from '@daedalus/ui/lib/called'
import { bytes, compact, DASH, num } from '@daedalus/ui/lib/format'
import type { MonitoringData } from '@daedalus/ui/modules/monitoring/data'
import { SCRAPE_NEIGHBOURS } from '@daedalus/ui/modules/monitoring/view/shared'
import { Gauge } from 'lucide-react'

// Server › Health › Metrics: where every figure is kept, and who does not hand in theirs.

type Metrics = Extract<MonitoringData, { tab: 'metrics' }>

/** Why nothing was handed in, in words; what it answered itself is under the pointer. */
const whyNot = (error: string): string =>
  /no such host|no route to host|host is down/.test(error)
    ? 'Its computer is off or away'
    : /connection refused/.test(error)
      ? 'Its computer is on, and nothing answers there'
      : /deadline exceeded|timeout/i.test(error)
        ? 'It took too long to answer'
        : error

export default function MetricsView({ data: d }: { data: Metrics }) {
  const who = useAddress()
  const all = (d.targetsUp ?? 0) + (d.targetsDown ?? 0)
  const { days, oldestDays } = d.retention
  return (
    <>
      <PageState>
        <span className="inline-flex items-center gap-2">
          <Dot state={d.targetsUp === null ? 'off' : 'ok'} />
          {d.targetsUp === null
            ? 'What is measured could not be read now'
            : `${num(d.targetsUp)} of ${num(all)} hand in their figures`}
        </span>
      </PageState>
      <ServiceHead
        logo="/icon-prometheus.svg"
        name="Prometheus"
        version={d.version}
        versionNote="from Prometheus itself"
        verdict={verdictOf(d.gap)}
        compare={compareOf(d.gap, 'as it says itself')}
        lede="Keeps the figures"
        actions={<Open name="Prometheus" host="prometheus" />}
      />
      <div className="flex flex-col gap-11">
        {d.down.length > 0 && (
          <Section title="No figures from">
            <Rows label="No figures from">
              {d.down.map((t) => (
                <Row
                  key={`${t.job}-${t.instance}`}
                  face={<Face owner={who(t.job).owner} icon={Gauge} />}
                  name={called(t.job)}
                  what={t.instance}
                  more={<span title={t.error}>{whyNot(t.error)}</span>}
                />
              ))}
            </Rows>
            <p className="explain">
              With what each one answered when it was last asked. A computer that sleeps is here
              too, and that is fine.
            </p>
          </Section>
        )}
        <Section title="How much it keeps">
          <Level
            title="Figures at once, 7 days"
            values={d.seriesTrend}
            hours={168}
            height={96}
            show={compact}
          />
          <p className="explain">
            What its memory is spent on. A step up that never comes down again is a service that
            makes a new figure for each thing it sees.
          </p>
        </Section>
        <div className={TWO}>
          <Section title="Store">
            <Facts
              list
              rows={[
                { k: 'Figures now', v: num(d.series) },
                {
                  k: 'New values',
                  v: d.samplesPerSec === null ? DASH : `${num(d.samplesPerSec)} a second`,
                },
                { k: 'On the disk', v: bytes(d.storageBytes) },
                { k: 'Kept for', v: days === null ? DASH : `${num(days)} days` },
                { k: 'Oldest', v: oldestDays === null ? DASH : `${num(oldestDays)} days ago` },
              ]}
            />
            <p className="explain">
              If the oldest is much younger than what should be kept, the store was full before.
            </p>
          </Section>
          <Section title="Slowest to hand in">
            <BarList
              items={d.slowestScrapes.map((s) => ({
                ...s,
                label: called(s.label),
                display: `${(s.value * 1000).toFixed(0)} ms`,
              }))}
              empty="Nothing was measured"
            />
          </Section>
        </div>
      </div>
      <Changelog gap={d.gap} />
      <LogBoard
        source={{ container: 'prometheus' }}
        title="What Prometheus wrote"
        neighbours={SCRAPE_NEIGHBOURS}
      />
    </>
  )
}
