import { Link } from '@tanstack/react-router'
import { Ago } from '../../../../components/ago'
import { Nothing } from '../../../../components/device/kit'
import { DevicePhoto } from '../../../../components/device/photo'
import { deviceTo } from '../../../../components/shell/open'
import type { NodeSystemData } from '../../../../lib/dashboard/node-system'
import { bytes, cpuName, DASH, num, pct, shortVendor, temp } from '../../../../lib/format'
import { type ChosenKind, partById, partMatching } from '../../../../lib/hardware/catalog'
import type { NodeRow } from '../../../../lib/repo/nodes'
import { Facts, Named, Subject, Subjects } from './facts'

/**
 * The parts. What a computer reports comes from its firmware, and the catalog
 * (lib/hardware/catalog.ts) adds a photograph; what nothing reports (the case, the
 * cooler, the supply) is chosen in its settings from the same catalog. A laptop
 * is its own case, cooler and supply.
 */
export function NodeBuildView({ d }: { d: NodeSystemData }) {
  const { node, telemetry: t } = d
  if (t === null) return null
  const laptop = t.machine.form === 'laptop' || node.os === 'macos'
  return (
    <Subjects>
      {laptop ? <Whole d={d} /> : <Chosen title="Case" kind="case" node={node} large />}
      {node.os !== 'macos' && <Motherboard d={d} />}
      <Processor d={d} />
      {!laptop && <Chosen title="Cooling" kind="cooler" node={node} />}
      <Memory d={d} />
      <Graphics d={d} />
      {!laptop && <Chosen title="Power supply" kind="psu" node={node} />}
    </Subjects>
  )
}

/** What was chosen for a computer that has said nothing yet. */
export function ChosenParts({ node }: { node: NodeRow }) {
  return (
    <Subjects>
      <Chosen title="Case" kind="case" node={node} large />
      <Chosen title="Cooling" kind="cooler" node={node} />
      <Chosen title="Power supply" kind="psu" node={node} />
    </Subjects>
  )
}

/** A computer that is one piece. */
function Whole({ d: { node, telemetry: t } }: { d: NodeSystemData }) {
  if (t === null) return null
  const mk = t.machine
  const id = mk.board_product ?? mk.model
  const part = partMatching('machine', id, node.policy.hardware?.finish)
  return (
    <Subject title="The computer">
      <Named
        large
        part={part}
        picture={<DevicePhoto os={node.os} model={id} hardware={node.policy.hardware} />}
        name={part?.name ?? mk.model ?? node.name}
        detail={part?.detail ?? `Made by ${shortVendor(mk.manufacturer)}`}
      />
      <Facts
        rows={[
          { k: 'Model', v: id },
          { k: 'Firmware', v: mk.bios_version, sub: mk.bios_date ?? undefined },
          {
            k: 'Its system was installed',
            v: t.os.installed_at === null ? null : <Ago at={t.os.installed_at} />,
          },
        ]}
      />
    </Subject>
  )
}

function Motherboard({ d: { telemetry: t } }: { d: NodeSystemData }) {
  if (t === null) return null
  const mk = t.machine
  const name = mk.board_product ?? mk.model
  const part = partMatching('board', name)
  return (
    <Subject title="Motherboard">
      <Named
        part={part}
        name={part?.name ?? name ?? 'Not read'}
        detail={part?.detail ?? shortVendor(mk.board_manufacturer ?? mk.manufacturer)}
      />
      <Facts rows={part?.specs ?? []} />
    </Subject>
  )
}

function Processor({ d: { status, telemetry: t } }: { d: NodeSystemData }) {
  if (t === null) return null
  const model = t.cpu.model ?? status?.cpu
  const part = partMatching('cpu', model)
  return (
    <Subject title="Processor">
      <Named
        part={part}
        name={cpuName(model)}
        {...(part === null ? {} : { detail: part.detail })}
      />
      <Facts
        rows={
          part?.specs ?? [
            {
              k: 'Cores',
              v:
                t.cpu.threads === t.cpu.cores
                  ? num(t.cpu.cores)
                  : `${num(t.cpu.cores)}, ${num(t.cpu.threads)} threads`,
            },
          ]
        }
      />
    </Subject>
  )
}

function Memory({ d: { telemetry: t } }: { d: NodeSystemData }) {
  if (t === null) return null
  const m = t.memory
  const first = m.modules[0]
  const part =
    partMatching('memory', first?.part_number) ?? partMatching('memory', first?.manufacturer)
  const fixed = m.slots === 0
  const free = m.slots === null ? null : m.slots - m.modules.length
  const room =
    m.max_capacity_bytes === null || m.total_bytes === null
      ? null
      : m.max_capacity_bytes - m.total_bytes
  return (
    <Subject title="Memory">
      <Named
        part={part}
        name={part?.name ?? `${bytes(m.total_bytes)} ${first?.kind ?? ''}`.trim()}
        {...(part === null
          ? first?.manufacturer == null
            ? {}
            : { detail: `Made by ${first.manufacturer}` }
          : { detail: part.detail })}
      />
      <Facts
        rows={[
          ...(part === null ? [] : [{ k: 'Installed', v: bytes(m.total_bytes) }]),
          ...(part === null || first?.kind == null ? [] : [{ k: 'Kind', v: first.kind }]),
          { k: 'Speed', v: first?.speed_mts == null ? null : `${num(first.speed_mts)} MT/s` },
          { k: 'Part number', v: first?.part_number ?? null },
          ...(m.modules.length > 1
            ? m.modules.map((x, i) => ({
                id: `slot${String(i)}`,
                k: x.locator ?? `Slot ${String(i + 1)}`,
                v: bytes(x.size_bytes),
              }))
            : []),
          fixed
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
        ]}
      />
    </Subject>
  )
}

function Graphics({ d: { node, telemetry: t } }: { d: NodeSystemData }) {
  if (t === null) return null
  if (t.gpus.length === 0)
    return (
      <Subject title="Graphics">
        <Nothing>No graphics card was read.</Nothing>
      </Subject>
    )
  // The card first; the one inside the processor after it.
  const cards = [...t.gpus].sort((a, b) => (b.vram_total_bytes ?? 0) - (a.vram_total_bytes ?? 0))
  return cards.map((g, i) => {
    const part = partMatching('gpu', g.name)
    return (
      <Subject key={`${g.name}-${String(i)}`} title={i === 0 ? 'Graphics' : 'Also there'}>
        <Named
          part={part}
          name={cpuName(g.name)}
          detail={
            part?.detail ??
            (g.vram_total_bytes === null
              ? 'It shares the computer’s memory'
              : `${bytes(g.vram_total_bytes)} of its own`)
          }
        />
        <Facts
          rows={
            // A PC has a page of its own for how they run.
            node.os === 'windows'
              ? (part?.specs ?? [])
              : [
                  { k: 'Busy', v: pct(g.usage_pct) },
                  { k: 'Memory in use', v: bytes(g.vram_used_bytes) },
                  { k: 'Temperature', v: temp(g.temperature_c) },
                  { k: 'Power', v: g.power_w === null ? DASH : `${g.power_w.toFixed(1)} W` },
                  { k: 'Driver', v: g.driver },
                ]
          }
        />
      </Subject>
    )
  })
}

const KIND: Record<ChosenKind, string> = {
  case: 'case',
  cooler: 'cooler',
  psu: 'power supply',
}

/** A part nothing reports: the catalog's entry when chosen, the way to choose it when not. */
function Chosen({
  title,
  kind,
  node,
  large = false,
}: {
  title: string
  kind: ChosenKind
  node: NodeRow
  large?: boolean
}) {
  const part = partById(node.policy.hardware?.[kind])
  return (
    <Subject title={title}>
      {part === null ? (
        <Nothing>
          A computer does not know its {KIND[kind]}. Choose it in its{' '}
          <Link {...deviceTo(node.id, 'settings')}>settings</Link>.
        </Nothing>
      ) : (
        <>
          <Named large={large} part={part} name={part.name} detail={part.detail} />
          <Facts rows={part.specs} />
        </>
      )}
    </Subject>
  )
}
