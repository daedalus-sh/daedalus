import { Level, TWO } from '@daedalus/ui/components/figure'
import { LogBoard } from '@daedalus/ui/components/logs'
import { PageState } from '@daedalus/ui/components/parts'
import { Changelog } from '@daedalus/ui/components/release-notes'
import {
  compareOf,
  ServiceHead,
  SOURCE_NOTE,
  verdictOf,
} from '@daedalus/ui/components/service-head'
import { EMPTY } from '@daedalus/ui/components/tokens'
import { BarList, Dot, Facts, Section } from '@daedalus/ui/components/viz'
import { called } from '@daedalus/ui/lib/called'
import { bytes, compact, DASH, ms, num } from '@daedalus/ui/lib/format'
import type { MonitoringData } from '@daedalus/ui/modules/monitoring/data'

// Server › Logs › Log store: how many lines come in, from whom, and whether any was lost on the way.

type Logs = Extract<MonitoringData, { tab: 'logs' }>

const LEVEL: Record<string, string> = {
  critical: 'Fatal',
  debug: 'Debug',
  error: 'Errors',
  fatal: 'Fatal',
  info: 'Notes',
  notice: 'Notices',
  trace: 'Trace',
  unknown: 'Not said',
  warn: 'Warnings',
  warning: 'Warnings',
}

export default function LogsView({ data: d }: { data: Logs }) {
  const lost = (d.ship.dropped24h ?? 0) > 0
  const off = d.logState === 'disabled' || d.logState === 'unavailable'
  return (
    <>
      <PageState>
        <span className="inline-flex items-center gap-2">
          <Dot state={off ? 'off' : lost || d.ship.configOk === false ? 'warn' : 'ok'} />
          {d.logState === 'disabled'
            ? 'No lines are kept: it is turned off'
            : off
              ? 'The store did not answer'
              : `${num(d.lines1h)} lines in the last hour, ${lost ? `${num(d.ship.dropped24h)} lost today` : 'none lost'}`}
        </span>
      </PageState>
      <ServiceHead
        logo="/icon-loki.svg"
        name="Loki"
        version={d.loki.version}
        versionNote="from Loki itself"
        verdict={verdictOf(d.loki.gap)}
        compare={compareOf(d.loki.gap, 'as it says itself')}
        lede="Keeps every line that anything writes"
      />
      <div className="flex flex-col gap-11">
        {off ? (
          <p className={EMPTY}>
            {d.logState === 'disabled'
              ? 'Turn the log store on to keep the lines.'
              : 'The counts are not there now. How the lines travel is measured apart, below.'}
          </p>
        ) : (
          <>
            <div className={TWO}>
              <Level title="Lines, 24 hours" values={d.volumeHistory} hours={24} show={compact} />
              <Level title="Errors, 24 hours" values={d.errorHistory} hours={24} show={num} />
            </div>
            <div className={TWO}>
              <Section title="Who writes most, 24 hours">
                <BarList
                  items={d.byStack.map((x) => ({
                    ...x,
                    label: called(x.label),
                    display: compact(x.value),
                  }))}
                  empty="Nothing was written"
                />
                <p className="explain">
                  Each line belongs to the service that wrote it. What was started by hand is one
                  line for all.
                  {(d.unregistered ?? 0) > 0 &&
                    ` ${num(d.unregistered)} lines came from something with no service.`}
                </p>
              </Section>
              <Section title="Most errors, 24 hours">
                <BarList
                  items={d.noisiest.map((x) => ({
                    ...x,
                    label: called(x.label),
                    display: num(x.value),
                  }))}
                  empty="No errors"
                />
              </Section>
            </div>
          </>
        )}
        <div className={TWO}>
          <Section title="On the way here">
            <Facts list rows={shipping(d)} />
            <p className="explain">
              A line is read, left out if it is known noise, then sent. Read less left out is what
              is sent: only what is under Lost is really gone. These figures are measured apart from
              the store, so they are still here when it is not.
            </p>
          </Section>
          {!off && (
            <Section title="By level, last hour">
              <BarList
                items={d.byLevel.map((x) => ({
                  label: LEVEL[x.label] ?? x.label,
                  value: x.value,
                  display: compact(x.value),
                }))}
                empty="Nothing said its level"
              />
            </Section>
          )}
        </div>
      </div>
      <Changelog gap={d.loki.gap} />
      <Changelog
        gap={d.alloy.gap}
        title="What changed, Alloy"
        foot={
          <p className="explain">
            What collects the lines, with versions of its own
            {d.alloy.running.version !== null && `: ${d.alloy.running.version} now`}. Read{' '}
            {SOURCE_NOTE[d.alloy.running.source]}.
          </p>
        }
      />
      <LogBoard
        source={{ container: 'loki' }}
        title="What the log store wrote"
        neighbours={[
          {
            source: { container: 'alloy' },
            label: 'Alloy',
            role: 'collects the lines and sends them here',
            note: 'It reads the journal of the server. If lines stopped arriving, look here first.',
          },
        ]}
      />
    </>
  )
}

function shipping(d: Logs) {
  const rate = (n: number | null) => (n === null ? DASH : `${num(n, 1)} lines a second`)
  const day = (n: number | null) =>
    n === null ? (
      DASH
    ) : n === 0 ? (
      'None'
    ) : (
      <span className="inline-flex items-center gap-2">
        <Dot state="warn" />
        {num(n)}
      </span>
    )
  const s = d.ship
  return [
    { k: 'Read', v: rate(s.journalPerSec) },
    { k: 'Left out, noise', v: rate(s.filteredPerSec) },
    { k: 'Sent', v: rate(s.sentPerSec) },
    { k: 'Coming in', v: d.ingestRate === null ? DASH : `${bytes(d.ingestRate)}/s` },
    { k: 'It takes', v: ms(s.lagSeconds === null ? null : s.lagSeconds * 1000) },
    { k: 'Lost, 24 hours', v: day(s.dropped24h) },
    { k: 'Sent again, 24 hours', v: day(s.retries24h) },
    {
      k: 'Its settings',
      v:
        s.configOk === null ? (
          DASH
        ) : s.configOk ? (
          'In use'
        ) : (
          <span className="inline-flex items-center gap-2">
            <Dot state="bad" />
            Refused, the ones before are in use
          </span>
        ),
    },
  ]
}
