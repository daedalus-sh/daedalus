import { Ago } from '../../../../components/ago'
import { Nothing } from '../../../../components/device/kit'
import { Build } from '../../../../components/hardware/build'
import {
  computerPieces,
  isWhole,
  memoryPart,
  modelOf,
} from '../../../../components/hardware/node-pieces'
import { useParts } from '../../../../components/hardware/use-parts'
import type { NodeSystemData } from '../../../../lib/dashboard/node-system'
import { bytes, DASH, num, pct, shortVendor, temp } from '../../../../lib/format'
import type { Parts } from '../../../../lib/hardware/parts'
import type { Piece } from '../../../../lib/hardware/piece'
import { Facts, Subject, Subjects } from './facts'

// Hardware of a computer: a picture of every part, then what each one is and says.

export function NodeBuildView({ d }: { d: NodeSystemData }) {
  const parts = useParts()
  const pieces = computerPieces(parts, d)
  const t = d.telemetry
  return (
    <div className="flex flex-col gap-11">
      <Build of={pieces} />
      {t === null ? (
        <Nothing>The rest shows when it is back.</Nothing>
      ) : (
        <Subjects>
          {pieces.map((p) => (
            <About key={p.id} p={p} d={d} t={t} parts={parts} />
          ))}
        </Subjects>
      )}
    </div>
  )
}

type Told = NonNullable<NodeSystemData['telemetry']>

/** What is known of one part: what it says of itself, and what its maker or the person says. */
function About({ p, d, t, parts }: { p: Piece; d: NodeSystemData; t: Told; parts: Parts }) {
  const specs = p.part?.specs ?? []
  const detail = p.part?.detail ?? ''
  const own = {
    machine: () => theMachine(d, t),
    memory: () => theMemory(t, parts),
    cpu: () =>
      specs.length > 0
        ? []
        : [
            {
              k: 'Cores',
              v:
                t.cpu.threads === t.cpu.cores
                  ? num(t.cpu.cores)
                  : `${num(t.cpu.cores)}, ${num(t.cpu.threads)} threads`,
            },
          ],
    gpu: () => (d.node.os === 'windows' ? [] : theGraphics(t, p)),
    board: () => [],
    case: () => [],
    cooler: () => [],
    psu: () => [],
    // A disk has a page of its own, with how full it is and how it wears.
    disk: () => [],
  }[p.kind]()
  if (specs.length === 0 && own.length === 0 && detail === '') return null
  return (
    <Subject title={p.title} {...(detail === '' ? {} : { note: detail })}>
      <Facts rows={[...specs, ...own]} />
    </Subject>
  )
}

function theMachine(d: NodeSystemData, t: Told) {
  const mk = t.machine
  return [
    { k: 'Model', v: modelOf(d) },
    { k: 'Made by', v: isWhole(d) ? shortVendor(mk.manufacturer) : null },
    { k: 'Firmware', v: mk.bios_version, sub: mk.bios_date ?? undefined },
    {
      k: 'Its system was installed',
      v: t.os.installed_at === null ? null : <Ago at={t.os.installed_at} />,
    },
  ]
}

function theMemory(t: Told, parts: Parts) {
  const m = t.memory
  const first = m.modules[0]
  const part = memoryPart(parts, t)
  const free = m.slots === null ? null : m.slots - m.modules.length
  const room =
    m.max_capacity_bytes === null || m.total_bytes === null
      ? null
      : m.max_capacity_bytes - m.total_bytes
  return [
    { k: 'Installed', v: bytes(m.total_bytes) },
    ...(first?.kind == null ? [] : [{ k: 'Kind', v: first.kind }]),
    ...(part !== null || first?.manufacturer == null
      ? []
      : [{ k: 'Made by', v: first.manufacturer }]),
    { k: 'Speed', v: first?.speed_mts == null ? null : `${num(first.speed_mts)} MT/s` },
    { k: 'Part number', v: first?.part_number ?? null },
    ...(m.modules.length > 1
      ? m.modules.map((x, i) => ({
          id: `slot${String(i)}`,
          k: x.locator ?? `Slot ${String(i + 1)}`,
          v: bytes(x.size_bytes),
        }))
      : []),
    m.slots === 0
      ? { k: 'Room for more', v: 'None, it is a part of the computer' }
      : {
          k: 'Room for more',
          v:
            free === null || room === null
              ? null
              : free === 0
                ? `Every slot is taken. It holds ${bytes(m.max_capacity_bytes)} at most`
                : `${bytes(room)} in ${num(free)} ${free === 1 ? 'slot' : 'slots'}`,
        },
  ]
}

/** How it runs. A PC has a page of its own for this. */
function theGraphics(t: Told, p: Piece) {
  const g = t.gpus.find((x) => x.name === p.said)
  return g === undefined
    ? []
    : [
        { k: 'Busy', v: pct(g.usage_pct) },
        { k: 'Memory in use', v: bytes(g.vram_used_bytes) },
        { k: 'Temperature', v: temp(g.temperature_c) },
        { k: 'Power', v: g.power_w === null ? DASH : `${g.power_w.toFixed(1)} W` },
        { k: 'Driver', v: g.driver },
      ]
}
