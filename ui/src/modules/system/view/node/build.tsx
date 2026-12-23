import { PART, PART_DETAIL, PART_ID, PART_NAME, PartPhoto } from '../../../../components/part'
import { Board, BoardGrid, Facts, Measures } from '../../../../components/viz'
import type { NodeSystemData } from '../../../../lib/dashboard/node-system'
import { cpuName, DASH, num, pct, shortVendor, temp } from '../../../../lib/format'
import { partById, partMatching } from '../../../../lib/hardware/catalog'
import { CasePanel, ChosenBoard, GraphicsPanel, MemoryFacts, PowerPanel } from './build-panels'
import { MONO, NOTE } from './shared'

/* ── Build ────────────────────────────────────────────────────────────── */

/**
 * The parts. What a computer reports comes from its firmware, and the catalog
 * (lib/hardware/catalog.ts) adds a photograph; what nothing reports (the case, the
 * cooler, the supply) is chosen in its settings from the same catalog. A laptop
 * is its own case, cooler and supply.
 */
export function NodeBuildView({ d }: { d: NodeSystemData }) {
  const f = buildFacts(d)
  if (f === null) return null
  return (
    <BoardGrid>
      <BoardPanel f={f} />

      <ProcessorPanel f={f} />

      <CoolingPanel f={f} />

      <MemoryPanel f={f} />

      <GraphicsPanel f={f} />

      <PowerPanel f={f} />

      <CasePanel f={f} />
    </BoardGrid>
  )
}

/** What every board reads, or null before the computer has sent a document. */
function buildFacts(d: NodeSystemData) {
  const { node, status } = d
  const t = d.telemetry
  if (t === null) return null
  const mk = t.machine
  const m = t.memory
  const first = m.modules[0]
  const soldered = m.slots === 0
  const mac = node.os === 'macos'
  const laptop = mk.form === 'laptop' || mac
  const boardPart = partMatching('board', mk.board_product ?? mk.model)
  const cpuPart = partMatching('cpu', t.cpu.model ?? status?.cpu)
  const memPart =
    partMatching('memory', first?.part_number) ?? partMatching('memory', first?.manufacturer)
  const machinePart = partMatching(
    'machine',
    mk.board_product ?? mk.model,
    node.policy.hardware?.finish,
  )
  const chosenCase = partById(node.policy.hardware?.case)
  const chosenCooler = partById(node.policy.hardware?.cooler)
  const chosenPsu = partById(node.policy.hardware?.psu)

  return {
    d,
    node,
    status,
    t,
    mk,
    m,
    first,
    soldered,
    mac,
    laptop,
    boardPart,
    cpuPart,
    memPart,
    machinePart,
    chosenCase,
    chosenCooler,
    chosenPsu,
  }
}

export type BuildFacts = NonNullable<ReturnType<typeof buildFacts>>

function BoardPanel({ f }: { f: BuildFacts }) {
  const { mk, mac, boardPart } = f
  return (
    <Board
      title={mac ? 'Logic board' : 'Motherboard'}
      span={4}
      aside={
        <span className={NOTE}>
          {mk.bios_version === null
            ? 'Firmware not read'
            : `${mac ? 'firmware' : 'BIOS'} ${mk.bios_version}`}
        </span>
      }
    >
      <div className={PART}>
        {boardPart !== null && <PartPhoto part={boardPart} />}
        <div className={PART_ID}>
          <strong className={PART_NAME}>{mk.board_product ?? mk.model ?? DASH}</strong>
          <span className={PART_DETAIL}>
            {boardPart?.detail ?? shortVendor(mk.board_manufacturer ?? mk.manufacturer)}
          </span>
        </div>
      </div>
      <Facts
        rows={[
          {
            k: mac ? 'Firmware' : 'BIOS',
            v: <span className={MONO}>{mk.bios_version ?? DASH}</span>,
          },
          { k: 'Built', v: mk.bios_date ?? DASH },
          { k: 'Vendor', v: shortVendor(mk.bios_vendor) },
          ...(mk.chip !== null ? [{ k: 'Chip', v: mk.chip }] : []),
          ...(boardPart?.specs ?? []),
        ]}
      />
    </Board>
  )
}

function ProcessorPanel({ f }: { f: BuildFacts }) {
  const { status, t, cpuPart } = f
  return (
    <Board
      title="Processor"
      span={4}
      aside={<span className={NOTE}>{temp(t.cpu.temperature_c)}</span>}
    >
      <div className={PART}>
        {cpuPart !== null && <PartPhoto part={cpuPart} />}
        <div className={PART_ID}>
          <strong className={PART_NAME}>{cpuName(t.cpu.model ?? status?.cpu)}</strong>
          <span className={PART_DETAIL}>
            {t.cpu.cores === null || t.cpu.threads === null
              ? 'Cores not read'
              : `${num(t.cpu.cores)} cores, ${num(t.cpu.threads)} threads`}
            {t.cpu.frequency_mhz !== null && `, ${(t.cpu.frequency_mhz / 1000).toFixed(1)} GHz`}
          </span>
        </div>
      </div>
      <Measures
        items={[
          { k: 'Temperature', v: temp(t.cpu.temperature_c) },
          { k: 'Busy', v: pct(t.cpu.usage_pct, 1) },
          {
            k: 'Clock',
            v: t.cpu.frequency_mhz === null ? DASH : `${num(t.cpu.frequency_mhz)} MHz`,
          },
          { k: 'Kind', v: status?.arch ?? DASH },
        ]}
      />
    </Board>
  )
}

function CoolingPanel({ f }: { f: BuildFacts }) {
  const { node, m, first, soldered, laptop, memPart, chosenCooler } = f
  return laptop ? (
    <Board title="Memory" span={4} aside={<span className={NOTE}>soldered</span>}>
      <MemoryFacts m={m} first={first} soldered={soldered} memPart={memPart} />
    </Board>
  ) : (
    <ChosenBoard title="Cooling" kind="cooler" part={chosenCooler} node={node} />
  )
}

function MemoryPanel({ f }: { f: BuildFacts }) {
  const { m, first, soldered, laptop, memPart } = f
  return (
    !laptop && (
      <Board
        title="Memory"
        span={4}
        aside={
          <span className={NOTE}>
            {m.slots === null ? DASH : `${num(m.modules.length)} of ${num(m.slots)} slots`}
          </span>
        }
      >
        <MemoryFacts m={m} first={first} soldered={soldered} memPart={memPart} />
      </Board>
    )
  )
}
