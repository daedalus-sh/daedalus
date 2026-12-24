import { useCut } from '../../../components/cut'
import { TWO } from '../../../components/figure'
import { Build } from '../../../components/hardware/build'
import { chosenPiece, several } from '../../../components/hardware/node-pieces'
import { useParts } from '../../../components/hardware/use-parts'
import { AllLink } from '../../../components/home/rows'
import { LogBoard } from '../../../components/logs'
import { PageState } from '../../../components/parts'
import { useDisks } from '../../../components/server/reads'
import { MONO } from '../../../components/tokens'
import { BarList, Dot, Facts, Section } from '../../../components/viz'
import { cpuName, DASH, num, pct, shortVendor, temp } from '../../../lib/format'
import type { ChosenKind } from '../../../lib/hardware/kept'
import type { Parts } from '../../../lib/hardware/parts'
import type { Piece } from '../../../lib/hardware/piece'
import { dated } from '../../../lib/home'
import { chooseServerPartFn } from '../../../server/parts'
import type { SystemData } from '../data'
import { diskName } from './disk-model'
import { HOST_READERS } from './shared'

// Server › System › Hardware: every part with its picture, and what each says of itself now.

type Hardware = Extract<SystemData, { tab: 'build' }>
type Disk = { model: string | null; temperature: number | null; rotationRate: number | null }

export function BuildView({ d }: { d: Hardware }) {
  const hw = d.hardware
  const board = hw.board
  const spin = d.fans.filter((f) => f.rpm > 0)
  const idle = d.fans.filter((f) => f.rpm <= 0)
  const slot = hw.memory
  const first = slot.modules[0]
  const disks = useDisks().value?.disks ?? []
  const volts = useCut(d.volts, 5)
  const parts = useParts()
  const pieces = serverPieces(parts, d, disks)
  const graphics = parts.matching('cpu', hw.cpu.model)?.specs.find((x) => x.k === 'Graphics')?.v
  return (
    <>
      <PageState>
        <span className="inline-flex items-center gap-2">
          <Dot state={spin.length > 0 || d.fans.length === 0 ? 'ok' : 'bad'} />
          {[
            d.cpu.tempC === null ? null : `Processor ${temp(d.cpu.tempC)}`,
            d.gpu.packageWatts === null
              ? null
              : `uses ${num(Math.round(d.gpu.packageWatts))}\u00a0W`,
            d.fans.length === 0
              ? null
              : spin.length === 0
                ? 'no fan turns'
                : `fan at ${num(spin[0]?.rpm)} rpm`,
          ]
            .filter((x) => x !== null)
            .join(', ')}
        </span>
      </PageState>
      <div className="flex flex-col gap-11">
        <Build of={pieces} />
        <div className={TWO}>
          <Section title="Processor">
            <Facts
              list
              rows={[
                { k: 'Busy', v: pct(d.cpu.usagePct) },
                {
                  k: 'Speed now',
                  v: ghz(d.cpu.frequencyMhz),
                },
                { k: 'At most', v: ghz(hw.cpu.maxMhz) },
                { k: 'Cores', v: `${num(hw.cpu.cores)}, for ${num(hw.cpu.threads)} at once` },
                { k: 'Socket', v: hw.cpu.socket ?? DASH },
              ]}
            />
          </Section>
          <Section title="Graphics">
            <Facts
              list
              rows={[
                { k: 'Chip', v: graphics === undefined ? DASH : `${graphics}, in the processor` },
                { k: 'Used by', v: clients(d.gpu.clients) },
                {
                  k: 'Busiest part',
                  v:
                    d.gpu.busiestEngine === null
                      ? DASH
                      : `${d.gpu.busiestEngine.name}, ${pct(d.gpu.busiestEngine.pct)}`,
                },
                {
                  k: 'Speed now',
                  v: d.gpu.frequencyMhz === 0 ? 'Asleep' : ghz(d.gpu.frequencyMhz),
                },
                { k: 'Uses', v: watts(d.gpu.powerWatts) },
                { k: 'With the processor', v: watts(d.gpu.packageWatts) },
              ]}
            />
            <p className="explain">
              It converts films and recognises photos. When nothing needs it, it sleeps and uses
              nothing.
            </p>
          </Section>
          <Section title="Fans">
            <Facts
              list
              rows={[
                ...spin.map((f) => ({ k: f.label, v: `${num(f.rpm)} rpm` })),
                {
                  k: 'Fan plugs',
                  v:
                    d.fans.length === 0
                      ? 'No sensor answers'
                      : `${num(spin.length)} of ${num(d.fans.length)} used`,
                },
              ]}
            />
            {idle.length > 0 && (
              <p className="m-0 mt-3 text-muted-foreground text-note">
                {`Nothing in: ${idle.map((f) => f.label).join(', ')}.`}
              </p>
            )}
          </Section>
          <Section title="Voltages">
            <div>
              <Facts
                list
                rows={volts.shown.map((v) => ({ k: v.label, v: `${v.value.toFixed(2)} V` }))}
              />
              {volts.more}
            </div>
            <p className="explain">
              What arrives on the motherboard. The power supply itself reports nothing, but one that
              begins to fail shows here first.
            </p>
          </Section>
          <Section
            title="Motherboard"
            aside={
              <AllLink
                to={{
                  to: '/c/$category',
                  params: { category: 'system' },
                  search: { tab: 'board' },
                }}
              >
                Firmware
              </AllLink>
            }
          >
            <Facts
              list
              rows={[
                { k: 'Model', v: board.model ?? DASH },
                { k: 'Made by', v: shortVendor(board.vendor) },
                { k: 'Revision', v: board.version ?? DASH },
                { k: 'Firmware', v: board.bios.version ?? DASH },
                { k: 'Firmware from', v: dated(board.bios.date) },
                { k: 'Firmware by', v: shortVendor(board.bios.vendor) },
              ]}
            />
          </Section>
          <Section title="Heat on the motherboard">
            <BarList
              items={d.temps.map((t) => ({
                label: t.label,
                value: t.value,
                display: `${t.value.toFixed(0)}°`,
              }))}
              max={100}
              empty="No sensor answers"
            />
          </Section>
          <Section title="Memory slots">
            <Facts
              list
              rows={[
                ...slot.modules.map((m) => ({
                  k: (m.locator ?? 'Slot').replace(/^Controller\d+-DIMM/, 'Slot '),
                  v: `${num(m.sizeGb)} GB ${m.type ?? ''}, ${num(m.speedMts)} MT/s${m.rank === null ? '' : `, rank ${num(m.rank)}`}`,
                })),
                { k: 'Part number', v: <span className={MONO}>{first?.partNumber ?? DASH}</span> },
                {
                  k: 'Room for',
                  v:
                    slot.maxCapacityGb === null || slot.totalGb === null
                      ? DASH
                      : `${num(slot.maxCapacityGb - slot.totalGb)} GB more`,
                },
              ]}
            />
          </Section>
          {CHOSEN.map((kind) => {
            const part = parts.server(kind)
            return part === null || part.specs.length === 0 ? null : (
              <Section key={kind} title={kind === 'case' ? 'Case' : NAMES[kind]}>
                <Facts list rows={part.specs} />
              </Section>
            )
          })}
        </div>
      </div>
      <LogBoard
        source={{ unit: 'daedalus-system-snapshot.service' }}
        title="What read the hardware wrote"
        neighbours={HOST_READERS}
      />
    </>
  )
}

const ghz = (mhz: number | null) => (mhz === null ? DASH : `${(mhz / 1000).toFixed(1)} GHz`)
const watts = (w: number | null) => (w === null ? DASH : w === 0 ? 'Nothing' : `${w.toFixed(1)} W`)
const clients = (n: number | null) =>
  n === null ? DASH : n === 1 ? '1 program' : `${num(n)} programs`

const CHOSEN = ['case', 'cooler', 'psu'] as const
const NAMES = { case: 'Case', cooler: 'Cooler', psu: 'Power supply' } as const

/** Every part of the server, by what it reports, and by what was chosen for what nothing reports. */
function serverPieces(parts: Parts, d: Hardware, disks: readonly Disk[]): Piece[] {
  const hw = d.hardware
  const first = hw.memory.modules[0]
  const cpu = parts.matching('cpu', hw.cpu.model)
  const board = parts.matching('board', hw.board.model)
  const memory = parts.matching('memory', first?.partNumber)
  const turning = d.fans.find((f) => f.rpm > 0)
  const chosen = (kind: ChosenKind, what: string) =>
    chosenPiece(
      parts,
      kind,
      parts.server(kind)?.id ?? null,
      (id) => chooseServerPartFn({ data: { kind, id } }),
      what,
    )
  const power = parts.server('psu')?.specs.find((x) => x.k === 'Power')?.v
  return [
    {
      id: 'cpu',
      kind: 'cpu',
      title: 'Processor',
      part: cpu,
      said: hw.cpu.model,
      name: cpu?.name ?? cpuName(hw.cpu.model),
      what: `${num(hw.cpu.cores)} cores, ${temp(d.cpu.tempC)}`,
    },
    {
      id: 'memory',
      kind: 'memory',
      title: 'Memory',
      part: memory,
      said: first?.partNumber ?? null,
      name: memory?.name ?? first?.type ?? 'Memory',
      shown: `${num(hw.memory.totalGb)} GB ${memory?.name ?? 'of memory'}`,
      what: `${first?.type ?? 'Memory'}, ${num(hw.memory.populated)} of ${num(hw.memory.slots)} slots`,
    },
    {
      id: 'board',
      kind: 'board',
      title: 'Motherboard',
      part: board,
      said: hw.board.model,
      name: board?.name ?? hw.board.model ?? 'Motherboard',
      what: `Firmware ${hw.board.bios.version ?? DASH}`,
    },
    chosen('cooler', turning === undefined ? 'Does not turn' : `${num(turning.rpm)} rpm`),
    ...[...new Set(disks.map((x) => x.model))].map((m): Piece => {
      const mine = disks.filter((x) => x.model === m)
      const warm = Math.max(0, ...mine.map((x) => x.temperature ?? 0))
      const part = parts.matching('disk', m)
      const name = part?.name ?? diskName(m)
      return {
        id: `disk ${m ?? ''}`,
        kind: 'disk',
        title: 'Disk',
        part,
        said: m,
        name,
        ...several(mine.length, name),
        what: warm === 0 ? 'Disk' : `${num(warm)}°`,
        turns: (mine[0]?.rotationRate ?? 0) > 0,
      }
    }),
    chosen('case', 'The case'),
    chosen('psu', power === undefined ? 'Power supply' : `Power supply, ${power}`),
  ]
}
