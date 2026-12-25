import { Bot, CircleX } from 'lucide-react'
import { Level, TWO } from '../../../components/figure'
import { AllLink, Face, Row, Rows } from '../../../components/home/rows'
import { LogBoard } from '../../../components/logs'
import { PageState } from '../../../components/parts'
import { useAddress } from '../../../components/server/addresses'
import { useBroke } from '../../../components/server/reads'
import { RunsLine } from '../../../components/server/running'
import { MONO } from '../../../components/tokens'
import { BarList, Chip, Facts, Section } from '../../../components/viz'
import type { Job } from '../../../host/controller/generated/Job'
import { called } from '../../../lib/called'
import { bytes, DASH, duration, num, pct } from '../../../lib/format'
import type { Tone } from '../../../lib/tone'
import type { SystemData } from '../data'
import { ENROLLMENT } from './enrollment-logs'
import { CONTROLLER, HOST_READERS } from './shared'

// Server › System › Performance: how hard the server works, whether anything waits, and how warm it is.

type Host = Extract<SystemData, { tab: 'host' }>

/** A temperature only takes colour when it is one to worry about. */
function heat(c: number): Tone {
  return c >= 85 ? 'bad' : c >= 75 ? 'warn' : 'muted'
}

/** A sensor in words: the processor's cores, or the chip that reads it. */
function sensor(label: string): string {
  const core = /^coretemp \d+ temp(\d+)$/.exec(label)
  if (core !== null) return core[1] === '1' ? 'Processor' : `Processor, sensor ${core[1] ?? ''}`
  const [chip = label, ...rest] = label.split(' ')
  const at = /(\d+)$/.exec(rest.join(' '))?.[1]
  if (/^nct/.test(chip)) return at === undefined ? 'Motherboard' : `Motherboard, sensor ${at}`
  return chip === 'nvme' ? 'SSD' : label
}

export function HostView({ d }: { d: Host }) {
  // The count is of now and the names are up to ten minutes old: with none failed, none is named.
  const names = d.failedUnits === 0 ? [] : d.failedUnitsList
  const failed = names.length > 0 || (d.failedUnits ?? 0) > 0
  const day = useBroke().value?.machine ?? null
  const of = (v: readonly (number | null)[] | undefined) =>
    (v ?? []).filter((x): x is number => x !== null)
  return (
    <>
      <PageState>
        <RunsLine />
      </PageState>
      <div className="flex flex-col gap-11">
        {(failed || d.containers.down.length > 0) && <Failed d={d} names={names} />}
        <div className={TWO}>
          <Section title="Processor" aside={pct(d.cpuPct)}>
            <Level title="Busy, 6 hours" values={d.cpuSpark} hours={6} show={(v) => pct(v)} />
          </Section>
          <Section title="Heat" aside={hottest(d)}>
            <Level
              title="Warmest, 24 hours"
              values={of(day?.heat)}
              hours={24}
              show={(v) => `${v.toFixed(0)}°`}
            />
          </Section>
          <Section title="Memory" aside={<AllLink to={TAB('memory')}>What uses it</AllLink>}>
            <Level
              title="In use, 24 hours"
              values={of(day?.memory)}
              hours={24}
              show={(v) => bytes(v)}
            />
          </Section>
          <Section title="Network">
            <Level
              title="In and out, 24 hours"
              values={of(day?.network)}
              hours={24}
              show={(v) => `${num(v, v < 10 ? 1 : 0)} Mbps`}
            />
          </Section>
        </div>
        <div className={TWO}>
          <Section title="Does anything wait?">
            <Facts
              list
              rows={[
                { k: 'For the processor', v: share(d.pressure.cpu) },
                { k: 'For memory', v: share(d.pressure.memory) },
                { k: 'For the disks', v: share(d.pressure.io) },
              ]}
            />
            <p className="explain">
              The share of the last five minutes in which something stood still for each. If the
              disks go up while the processor stays low, the disks are the slow part.
            </p>
          </Section>
          <Section title="Waiting to run">
            <Facts
              list
              rows={[
                { k: 'Last minute', v: load(d.load.m1, d.cores) },
                { k: '5 minutes', v: load(d.load.m5, d.cores) },
                { k: '15 minutes', v: load(d.load.m15, d.cores) },
              ]}
            />
            <p className="explain">
              Programs that run or want to, on average. The processor does {num(d.cores)} at once;
              more than that has to wait.
            </p>
          </Section>
          <Section title="Warmest parts">
            <BarList
              items={d.temps.map((t) => ({
                label: sensor(t.label),
                value: t.value,
                display: `${t.value.toFixed(0)}°`,
                tone: heat(t.value),
              }))}
              max={100}
              empty="No sensor answers"
            />
            <p className="explain">Amber from 75°, red from 85°.</p>
          </Section>
          <Daedalus c={d.controller} />
        </div>
        <Section
          title="The system"
          aside={
            <AllLink to={{ to: '/computers/home/$page', params: { page: 'nixos' } }}>
              Restart, or go back
            </AllLink>
          }
        >
          <Facts
            list
            rows={[
              { k: 'On for', v: duration(d.uptimeSeconds) },
              { k: 'Kernel', v: d.kernel ?? DASH },
              { k: 'States to go back to', v: num(d.generations.length) },
            ]}
          />
        </Section>
      </div>
      <LogBoard
        source={{ unit: 'init.scope' }}
        title="What the system wrote"
        neighbours={[CONTROLLER, ...HOST_READERS, ...ENROLLMENT]}
      />
    </>
  )
}

const TAB = (tab: string) =>
  ({ to: '/c/$category', params: { category: 'system' }, search: { tab } }) as const

const hottest = (d: Host) =>
  d.temps.length === 0 ? DASH : `${Math.max(...d.temps.map((t) => t.value)).toFixed(0)}°`

function share(v: number | null): string {
  if (v === null) return DASH
  return v < 0.05 ? 'Never' : `${pct(v, 1)} of the time`
}
const load = (v: number | null, of: number | null) =>
  v === null ? DASH : `${num(v, 1)} of ${num(of)}`

/** Only drawn while something failed: a fault opens the page. */
function Failed({ d, names }: { d: Host; names: Host['failedUnitsList'] }) {
  const who = useAddress()
  return (
    <Section title="Failed">
      <Rows label="Failed">
        {names.map((u) => {
          const unit = u.unit.replace(/\.service$/, '')
          const name = called(unit)
          return (
            <Row
              key={u.unit}
              face={<Face owner={null} icon={CircleX} />}
              name={name}
              what={name === unit ? (u.description ?? '') : unit}
              value={<Chip tone="bad">{u.subState === 'failed' ? 'Failed' : u.subState}</Chip>}
            />
          )
        })}
        {d.containers.down.map((c) => (
          <Row
            key={c}
            face={<Face owner={who(c).owner} icon={CircleX} />}
            name={c}
            what="Does not answer"
            value={<Chip tone="bad">Not running</Chip>}
          />
        ))}
      </Rows>
      {names.length === 0 && (d.failedUnits ?? 0) > 0 && (
        <p className="m-0 text-muted-foreground text-ui">
          {`${num(d.failedUnits)} failed. The names follow within ten minutes.`}
        </p>
      )}
    </Section>
  )
}

/** The program behind this page, as it answers for itself. */
function Daedalus({ c }: { c: Host['controller'] }) {
  if (!c.reachable)
    return (
      <Section title="Daedalus" aside={<Chip tone="bad">Does not answer</Chip>}>
        <p className="m-0 text-ui">{c.error}</p>
      </Section>
    )
  return (
    <Section title="Daedalus">
      <Facts
        list
        rows={[
          {
            k: 'Version',
            v: (
              <span className={MONO} title={c.version}>
                {c.version.split('+')[0]}
              </span>
            ),
          },
          { k: 'On for', v: duration(c.uptimeSecs) },
          {
            k: 'Claude',
            v:
              c.claude === null
                ? DASH
                : !c.claude.wanted
                  ? 'Off here'
                  : c.claude.reporting
                    ? word(c.claude.state ?? 'answers')
                    : 'Does not answer',
          },
          { k: 'What it reports', v: word(c.telemetry) },
          { k: 'It keeps', v: keeps(c.holds) },
          { k: 'API', v: String(c.api) },
        ]}
      />
      {c.capabilities.length > 0 && (
        <details className="mt-3 text-ui">
          <summary className="inline-flex min-h-8 cursor-pointer items-center gap-2 text-muted-foreground hover:text-foreground">
            <Bot aria-hidden="true" className="size-4" />
            {`${num(c.capabilities.length)} things it can do`}
          </summary>
          <p className={`m-0 mt-2 ${MONO} text-muted-foreground wrap-anywhere`}>
            {c.capabilities.join(', ')}
          </p>
        </details>
      )}
    </Section>
  )
}
const word = (s: string) => s.charAt(0).toUpperCase() + s.slice(1)

const JOB: Record<Job, string> = {
  settings: 'the settings',
  'sign-in': 'sign-in',
  database: 'the database',
  door: 'the way in',
  builds: 'the builds',
  unknown: 'something newer than this page',
}

/** The jobs this computer does for the home, in words. */
const keeps = (jobs: Job[]) =>
  word(new Intl.ListFormat('en').format(jobs.map((j) => JOB[j])) || 'nothing')
