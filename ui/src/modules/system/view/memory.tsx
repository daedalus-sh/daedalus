import { useState } from 'react'
import { Find, useCut } from '../../../components/cut'
import { TWO } from '../../../components/figure'
import { useParts } from '../../../components/hardware/use-parts'
import { LogBoard } from '../../../components/logs'
import { PageState } from '../../../components/parts'
import {
  CELL_NAME,
  CELL_QUIET,
  TABLE,
  TABLE_EMPTY,
  TABLE_HEAD,
  TABLE_ROW,
} from '../../../components/table'
import { MONO } from '../../../components/tokens'
import { BarList, Dot, Facts, Parts, Progress, Section } from '../../../components/viz'
import { called } from '../../../lib/called'
import { cn } from '../../../lib/cn'
import { bytes, DASH, num, pct } from '../../../lib/format'
import type { SystemData } from '../data'
import { HOST_READERS } from './shared'

// Server › System › Memory: what fills it, who uses the most, and who is kept under a limit.

type Memory = Extract<SystemData, { tab: 'memory' }>

export function MemoryView({ d }: { d: Memory }) {
  const kills = d.oomKills ?? 0
  const empty = d.available === null ? null : Math.max(0, d.available - (d.cached ?? 0))
  return (
    <>
      <PageState>
        <span className="inline-flex items-center gap-2">
          <Dot state={d.available === null ? 'off' : 'ok'} />
          {d.available === null
            ? 'Memory could not be read now'
            : `${bytes(d.available)} free for whoever asks, of ${bytes(d.total)}`}
        </span>
      </PageState>
      <div className="flex flex-col gap-11">
        <Section title="What fills it" aside={empty === null ? undefined : `${bytes(empty)} empty`}>
          <Filling d={d} />
          <p className="explain">
            What is kept warm for the disks is given back at once when a program needs it, so a full
            bar is normal.
          </p>
        </Section>
        <div className={TWO}>
          <Section title="Uses the most">
            <BarList
              items={d.topMemory.map((m) => ({
                ...m,
                label: called(m.label),
                display: bytes(m.value),
              }))}
              empty="Nothing was measured"
            />
            <p className="explain">
              Files a program read lately count too, so one that works with many files is always
              near its limit, and healthy.
            </p>
          </Section>
          <div className="flex flex-col gap-11">
            <Section title="Stopped for memory">
              {d.oomKills === null ? (
                <p className="m-0 text-muted-foreground text-ui">Could not be read now.</p>
              ) : kills === 0 && d.oomKilled.length === 0 ? (
                <p className="m-0 text-ui">Never.</p>
              ) : (
                <BarList
                  items={d.oomKilled.map((o) => ({ ...o, label: called(o.label) }))}
                  tone="warn"
                />
              )}
              <p className="explain">
                When a program goes over its limit it is stopped. That is the sign that a limit is
                too low.
              </p>
            </Section>
            <Section title="Kept warm for the disks">
              <Facts
                list
                rows={[
                  { k: 'Now', v: bytes(d.arc.size) },
                  { k: 'At most', v: bytes(d.arc.max) },
                  { k: 'At least', v: bytes(d.arc.min) },
                  { k: 'Reads it answers', v: pct(d.arc.hitRate, 1) },
                ]}
              />
            </Section>
            <Section title="Pressed together">
              <Facts
                list
                rows={[
                  {
                    k: 'Now',
                    v:
                      d.zram.used === null
                        ? DASH
                        : d.zram.used === 0
                          ? 'Nothing'
                          : bytes(d.zram.used),
                  },
                  { k: 'Room for', v: bytes(d.zram.total) },
                ]}
              />
              <p className="explain">
                When memory runs short, what is used least is compressed here. Anything in it means
                memory was short at some time.
              </p>
            </Section>
          </div>
        </div>
        <Limits d={d} />
        <Sticks d={d} />
      </div>
      <LogBoard
        source={{ stack: 'kernel' }}
        title="What the kernel wrote"
        neighbours={HOST_READERS}
      />
    </>
  )
}

/** The whole memory in one bar: the biggest programs, the rest, what is kept warm, and what is free. */
function Filling({ d }: { d: Memory }) {
  if (d.total === null || d.available === null)
    return <p className="m-0 text-muted-foreground text-ui">Could not be read now.</p>
  const arc = d.arc.size ?? 0
  const programs = Math.max(0, d.total - d.available - arc)
  const parts = [
    { label: 'Programs', value: programs },
    { label: 'Kept warm for the disks', value: arc },
    { label: 'Files read lately', value: d.cached ?? 0 },
    ...(d.dirty === null || d.dirty < 100_000_000
      ? []
      : [{ label: 'To be written', value: d.dirty }]),
  ]
  return <Parts parts={parts.map((p) => ({ ...p, display: bytes(p.value) }))} total={d.total} />
}

const CAP = cn(
  'grid grid-cols-[minmax(0,1fr)_110px_minmax(100px,220px)_90px] items-center gap-x-6',
  'max-rail:grid-cols-[minmax(0,1fr)_auto] max-rail:gap-x-3',
)
const RIGHT = 'text-right tabular-nums'

function Limits({ d }: { d: Memory }) {
  const [find, setFind] = useState('')
  const share = (c: Memory['capped'][number]) =>
    c.usageBytes === null || c.limitBytes === 0 ? null : (c.usageBytes / c.limitBytes) * 100
  const all = [...d.capped]
    .sort((a, b) => (share(b) ?? -1) - (share(a) ?? -1))
    .filter((c) => `${called(c.name)} ${c.name}`.toLowerCase().includes(find.trim().toLowerCase()))
  const { shown, more } = useCut(all, 10, find.trim() !== '')
  return (
    <Section
      title="Limits"
      aside={<Find value={find} onChange={setFind} className="max-rail:hidden" />}
      note={`${num(d.capped.length)} programs have one, ${num(d.uncapped)} do not.`}
    >
      <ul className={TABLE}>
        <li aria-hidden="true" className={cn(CAP, TABLE_HEAD)}>
          <span>Program</span>
          <span className={cn(RIGHT, 'max-rail:hidden')}>Uses</span>
          <span className="max-rail:hidden">Of its limit</span>
          <span className={RIGHT}>Limit</span>
        </li>
        {all.length === 0 && (
          <li className={TABLE_EMPTY}>{find === '' ? 'No program has a limit.' : 'None found.'}</li>
        )}
        {shown.map((c) => {
          const s = share(c)
          return (
            <li key={c.name} className={cn(CAP, TABLE_ROW)}>
              <span className={cn(CELL_NAME, 'truncate')} title={c.name}>
                {called(c.name)}
              </span>
              <span className={cn(RIGHT, CELL_QUIET, 'max-rail:hidden')}>
                {bytes(c.usageBytes)}
              </span>
              <span className="flex items-center gap-2.5 max-rail:hidden">
                <Progress pct={s} />
                <span className={cn(CELL_QUIET, RIGHT, 'w-9 flex-none')}>{pct(s)}</span>
              </span>
              <span className={RIGHT}>
                <span className="hidden text-muted-foreground max-rail:inline">
                  {bytes(c.usageBytes)} of{' '}
                </span>
                {bytes(c.limitBytes)}
              </span>
            </li>
          )
        })}
      </ul>
      {more}
      <p className="explain">
        A program at its limit is often fine: the files it read fill it up. One that was stopped for
        memory needs more.
      </p>
    </Section>
  )
}

function Sticks({ d }: { d: Memory }) {
  const m = d.modules
  const first = m.modules[0]
  const kit = useParts().matching('memory', first?.partNumber)
  return (
    <Section title="The sticks">
      <Facts
        list
        rows={[
          ...(kit === null ? [] : [{ k: 'Kit', v: kit.name }]),
          {
            k: 'Installed',
            v: m.totalGb === null ? DASH : `${num(m.totalGb)} GB ${first?.type ?? ''}`.trim(),
          },
          { k: 'Speed', v: first?.speedMts == null ? DASH : `${num(first.speedMts)} MT/s` },
          { k: 'Part number', v: <span className={MONO}>{first?.partNumber ?? DASH}</span> },
          {
            k: 'Slots',
            v: m.slots === null ? DASH : `${num(m.populated)} of ${num(m.slots)} used`,
          },
          {
            k: 'Room for',
            v:
              m.maxCapacityGb === null || m.totalGb === null
                ? DASH
                : `${num(m.maxCapacityGb - m.totalGb)} GB more`,
          },
        ]}
      />
    </Section>
  )
}
