import type { Telemetry } from '../../host/controller/generated'
import type { NodeSystemData } from '../../lib/dashboard/node-system'
import { bytes, cpuName, num, shortVendor, temp } from '../../lib/format'
import { appleModel } from '../../lib/hardware/apple'
import type { ChosenKind } from '../../lib/hardware/kept'
import type { Parts } from '../../lib/hardware/parts'
import type { Piece } from '../../lib/hardware/piece'
import type { NodeRow } from '../../lib/repo/nodes'
import { saveNodePolicyFn } from '../../server/nodes'

// What a computer, a phone or a tablet is built of, from what it last said of itself.

type Hardware = NonNullable<NodeRow['policy']['hardware']>

const saves = (n: NodeRow, key: keyof Hardware) => (id: string | null) => {
  const { [key]: _was, ...rest } = n.policy.hardware ?? {}
  const hardware: Hardware = id === null ? rest : { ...rest, [key]: id }
  const none = Object.keys(hardware).length === 0
  return saveNodePolicyFn({
    data: { id: n.id, set: none ? {} : { hardware }, unset: none ? ['hardware'] : [] },
  })
}

const CHOSEN: Record<ChosenKind, { title: string; one: string }> = {
  case: { title: 'Case', one: 'case' },
  cooler: { title: 'Cooler', one: 'cooler' },
  psu: { title: 'Power supply', one: 'power supply' },
}

/** A part nothing reports: the one chosen, or the way to choose it. */
export function chosenPiece(
  parts: Parts,
  kind: ChosenKind,
  now: string | null,
  set: (id: string | null) => Promise<unknown>,
  what?: string,
): Piece {
  const { title, one } = CHOSEN[kind]
  const part = parts.byId(now)
  return {
    id: kind,
    kind,
    title,
    part,
    said: null,
    name: part?.name ?? `Choose the ${one}`,
    ...(part === null ? {} : { what: what ?? title }),
    choose: {
      label: `Which ${one}`,
      of: parts.ofKind(kind),
      now: part?.id ?? null,
      adds: true,
      set,
    },
  }
}

/** What a whole machine calls itself: a computer's board says more than its model. */
export const modelOf = ({ node: n, telemetry: t }: Pick<NodeSystemData, 'node' | 'telemetry'>) =>
  t?.machine.board_product ?? t?.machine.model ?? n.device?.model ?? null

/** One that is finished as it is sold: a Mac, a laptop, a phone. */
export const isWhole = ({ node: n, telemetry: t }: Pick<NodeSystemData, 'node' | 'telemetry'>) =>
  n.light || n.os === 'macos' || t?.machine.form === 'laptop'

export function wholePiece(parts: Parts, n: NodeRow, model: string | null, what: string): Piece {
  const finish = n.policy.hardware?.finish ?? null
  const part = parts.matching('machine', model, finish)
  const colours = parts.colours(model)
  const name = part?.name ?? (model === null ? n.name : appleModel(model))
  return {
    id: 'whole',
    kind: 'machine',
    title: what,
    part,
    said: model,
    name,
    what: part?.finish === undefined ? what : part.finish.name,
    os: n.os,
    folds: !/mac (mini|studio|pro)|imac/i.test(name),
    ...(colours.length < 2
      ? {}
      : {
          choose: {
            label: 'Which colour',
            of: colours.map((c) => ({ id: c.finish?.id ?? c.id, name: c.finish?.name ?? c.name })),
            now: part?.finish?.id ?? null,
            adds: false,
            set: saves(n, 'finish'),
          },
        }),
  }
}

const HELD: Record<string, string> = { ipados: 'Tablet', watchos: 'Watch' }

/** What a phone, a tablet or a watch has in it. None of it says its maker, so only the whole takes a name. */
export function lightPieces(
  parts: Parts,
  n: NodeRow,
  f: { model: string | null; memory: number | null; storage: number | null },
): Piece[] {
  const inside = (id: string, kind: 'memory' | 'disk', title: string, size: number | null) =>
    size === null
      ? []
      : [
          {
            id,
            kind,
            title,
            part: null,
            said: null,
            name: bytes(size),
            what: title,
            soldered: true,
          },
        ]
  return [
    wholePiece(parts, n, f.model, HELD[n.os] ?? 'Phone'),
    ...inside('memory', 'memory', 'Memory', f.memory),
    ...inside('storage', 'disk', 'Storage', f.storage),
  ]
}

/** The same model twice is one picture, with how many there are. */
function grouped<T>(of: readonly T[], name: (x: T) => string): { name: string; all: T[] }[] {
  const by = new Map<string, T[]>()
  for (const x of of) by.set(name(x), [...(by.get(name(x)) ?? []), x])
  return [...by].map(([n, all]) => ({ name: n, all }))
}
export const several = (n: number, name: string) => (n > 1 ? { shown: `${num(n)} × ${name}` } : {})

/** The memory's part: by its number, or by who made it. */
export const memoryPart = (parts: Parts, t: Telemetry) => {
  const first = t.memory.modules[0]
  return (
    parts.matching('memory', first?.part_number) ?? parts.matching('memory', first?.manufacturer)
  )
}

function inside(parts: Parts, t: Telemetry, cpuSaid: string | null) {
  const cpu = t.cpu.model ?? cpuSaid
  const ofCpu = parts.matching('cpu', cpu)
  const processor: Piece = {
    id: 'cpu',
    kind: 'cpu',
    title: 'Processor',
    part: ofCpu,
    said: cpu,
    name: ofCpu?.name ?? cpuName(cpu),
    what: [
      `${num(t.cpu.cores)} cores`,
      t.cpu.temperature_c === null ? null : temp(t.cpu.temperature_c),
    ]
      .filter((x) => x !== null)
      .join(', '),
  }
  const m = t.memory
  const first = m.modules[0]
  const ofMemory = memoryPart(parts, t)
  const memory: Piece = {
    id: 'memory',
    kind: 'memory',
    title: 'Memory',
    part: ofMemory,
    said: first?.part_number ?? null,
    name:
      ofMemory?.name ??
      ([first?.manufacturer, first?.kind].filter((x) => x != null).join(' ') || 'Memory'),
    shown: `${bytes(m.total_bytes)} ${ofMemory?.name ?? first?.kind ?? ''}`.trim(),
    what:
      m.slots === null || m.slots === 0
        ? 'Memory'
        : `Memory, ${num(m.modules.length)} of ${num(m.slots)} slots`,
  }
  // The card first; the one inside the processor after it, and of a Mac not again.
  const cards = [...t.gpus]
    .sort((a, b) => (b.vram_total_bytes ?? 0) - (a.vram_total_bytes ?? 0))
    .filter((g) => cpuName(g.name) !== cpuName(cpu))
  const graphics = grouped(cards, (g) => g.name).map(({ name, all }, i): Piece => {
    const part = parts.matching('gpu', name)
    const own = all[0]?.vram_total_bytes ?? null
    return {
      id: `gpu ${name}`,
      kind: 'gpu',
      title: 'Graphics',
      part,
      said: name,
      name: part?.name ?? cpuName(name),
      ...several(all.length, part?.name ?? cpuName(name)),
      what: own === null || i > 0 ? 'Graphics' : `Graphics, ${bytes(own)}`,
    }
  })
  const disks = grouped(
    t.drives.filter((x) => x.removable !== true),
    (x) => x.name,
  ).map(({ name, all }): Piece => {
    const part = parts.matching('disk', name)
    const size = all[0]?.size_bytes ?? null
    return {
      id: `disk ${name}`,
      kind: 'disk',
      title: 'Disk',
      part,
      said: name,
      name: part?.name ?? (name === '' ? 'Disk' : name),
      ...several(all.length, part?.name ?? name),
      what: size === null ? 'Disk' : `Disk, ${bytes(size)}`,
      turns: all[0]?.kind === 'hdd',
    }
  })
  return { processor, memory, graphics, disks }
}

/** Every part of a computer. One that sleeps still says what it is, and what was chosen for it. */
export function computerPieces(parts: Parts, d: NodeSystemData): Piece[] {
  const { node: n, telemetry: t, status } = d
  const model = modelOf(d)
  const all = t === null ? null : inside(parts, t, status?.cpu ?? null)
  if (isWhole(d)) {
    const whole = wholePiece(parts, n, model, 'The computer')
    const onBoard = (p: Piece): Piece => (n.os === 'macos' ? { ...p, soldered: true } : p)
    return all === null
      ? [whole]
      : [whole, all.processor, onBoard(all.memory), ...all.graphics, ...all.disks.map(onBoard)]
  }
  const chosen = (kind: ChosenKind) =>
    chosenPiece(parts, kind, n.policy.hardware?.[kind] ?? null, saves(n, kind))
  const ofBoard = parts.matching('board', model)
  const maker = t?.machine.board_manufacturer ?? t?.machine.manufacturer ?? null
  const board: Piece[] =
    model === null
      ? []
      : [
          {
            id: 'board',
            kind: 'board',
            title: 'Motherboard',
            part: ofBoard,
            said: model,
            name: ofBoard?.name ?? model,
            what: maker === null ? 'Motherboard' : `Motherboard, ${shortVendor(maker)}`,
          },
        ]
  return [
    chosen('case'),
    ...board,
    ...(all === null ? [] : [all.processor]),
    chosen('cooler'),
    ...(all === null ? [] : [all.memory, ...all.graphics, ...all.disks]),
    chosen('psu'),
  ]
}
