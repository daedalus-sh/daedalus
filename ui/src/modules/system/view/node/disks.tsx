import { type LineRow, Nothing } from '../../../../components/device/kit'
import { Level, LevelList } from '../../../../components/device/level'
import { State } from '../../../../components/device/overview'
import { useParts } from '../../../../components/hardware/use-parts'
import type { DotState } from '../../../../components/viz'
import type { Disk, Drive, Telemetry } from '../../../../host/controller/generated'
import type { NodeSystemData } from '../../../../lib/dashboard/node-system'
import { bytes, DASH, duration, num, pct, temp } from '../../../../lib/format'
import { Facts, Named, Subject, Subjects } from './facts'
import { hot, share } from './shared'

const HEALTH: Record<string, [DotState, string]> = {
  healthy: ['ok', 'Healthy'],
  verified: ['ok', 'Healthy'],
  warning: ['warn', 'Needs a look'],
  unhealthy: ['bad', 'Failing'],
  failing: ['bad', 'Failing'],
  'not supported': ['off', 'Does not say'],
}

/** What is not free: on a Mac the used figure is of one part of the disk alone. */
const taken = (v: Disk): number | null =>
  v.free_bytes === null || v.total_bytes === null ? v.used_bytes : v.total_bytes - v.free_bytes

/** "Games (D:)", or the one name when they are the same. */
const called = (v: Disk): string => {
  const at = v.mount.replace(/\\$/, '')
  // One the system made for itself is called by its number.
  if (/^[0-9A-F]{8}(-[0-9A-F]{4}){3}-/i.test(v.name ?? '')) return 'Not named'
  if (v.name === null || v.name === '' || v.name === at) return at
  return /^[A-Z]:$/.test(at) ? `${v.name} (${at})` : v.name
}

const Volumes = ({ of }: { of: Disk[] }) => (
  <LevelList>
    {of.map((v) => {
      const full = share(taken(v), v.total_bytes)
      return (
        <Level
          key={v.mount}
          name={called(v)}
          value={`${bytes(v.free_bytes)} free of ${bytes(v.total_bytes)}`}
          share={full}
          low={hot(full)}
        />
      )
    })}
  </LevelList>
)

const formats = (of: Disk[]): LineRow => ({
  k: 'Format',
  v: [...new Set(of.map((v) => v.fs).filter((x): x is string => x !== null))]
    .map((x) => x.toUpperCase())
    .join(', '),
})

/** A drive each: what it is, how it wears, and what is on it. */
export function NodeDisksView({ d }: { d: NodeSystemData }) {
  const t = d.telemetry
  if (t === null) return null
  const on = new Set(t.drives.flatMap((x) => x.volumes))
  const rest = t.disks.filter((v) => !on.has(v.mount))
  // A Mac's other parts of one disk share its room, so a bar of their own would count it twice.
  const shares = (v: Disk, of: Disk[]) =>
    of.some((x) => x.total_bytes === v.total_bytes && x.free_bytes === v.free_bytes)
  const known = t.disks.filter((v) => on.has(v.mount))
  const loose = rest.filter((v) => !shares(v, known))
  return (
    <Subjects>
      {t.drives.map((x, i) => (
        <DriveSubject
          key={`${x.name}-${String(i)}`}
          x={x}
          title={titleOf(x, i, t)}
          volumes={known.filter((v) => x.volumes.includes(v.mount))}
          parts={rest.filter((v) =>
            shares(
              v,
              known.filter((k) => x.volumes.includes(k.mount)),
            ),
          )}
        />
      ))}
      {loose.length > 0 && (
        <Subject title={t.drives.length === 0 ? 'Storage' : 'Also there'}>
          <Volumes of={loose} />
          <Facts
            rows={[
              ...loose
                .filter((v) => called(v) === 'Not named')
                .map((v) => ({ id: v.mount, k: 'Its number', code: v.name })),
              formats(loose),
            ]}
          />
        </Subject>
      )}
      {t.drives.length === 0 && t.disks.length === 0 && <Nothing>No disk was read.</Nothing>}
    </Subjects>
  )
}

const kindOf = (x: Drive) =>
  x.kind === 'ssd' || x.bus === 'nvme' ? 'Solid state' : x.kind === null ? 'Drive' : 'Hard disk'

const titleOf = (x: Drive, i: number, t: Telemetry) =>
  t.drives.length === 1 ? 'The disk' : `${kindOf(x)} ${String(i + 1)}`

function DriveSubject({
  x,
  title,
  volumes,
  parts,
}: {
  x: Drive
  title: string
  volumes: Disk[]
  parts: Disk[]
}) {
  const part = useParts().matching('disk', x.name)
  const [dot, words] = HEALTH[x.health ?? ''] ?? ['off', 'Health not read']
  return (
    <Subject title={title} aside={<State dot={dot}>{words}</State>}>
      <Named
        p={{
          id: x.name,
          kind: 'disk',
          title: 'Disk',
          part,
          said: x.name,
          name: part?.name ?? (x.name === '' ? 'Not named' : x.name),
          turns: x.kind === 'hdd',
        }}
        detail={[
          kindOf(x),
          x.bus?.toUpperCase().replace('NVME', 'NVMe'),
          x.size_bytes === null ? null : bytes(x.size_bytes),
          x.removable === true ? 'can be taken out' : null,
        ]
          .filter((s) => s != null)
          .join(', ')}
      />
      {volumes.length > 0 && <Volumes of={volumes} />}
      <Facts
        rows={[
          ...parts.map((v) => ({
            id: v.mount,
            k: called(v),
            v: bytes(v.used_bytes),
            sub: 'A part of the same disk, and of its room.',
          })),
          { k: 'Temperature', v: temp(x.temperature_c) },
          {
            k: 'Has run for',
            v: x.power_on_hours === null ? DASH : duration(x.power_on_hours * 3600),
          },
          { k: 'Life used', v: pct(x.wear_pct) },
          { k: 'Read errors', v: num(x.read_errors) },
          { k: 'Write errors', v: num(x.write_errors) },
          ...(volumes.length === 0 ? [] : [formats(volumes)]),
          { k: 'Firmware', v: x.firmware },
          // Its picture has the name people call it by.
          ...(part === null ? [] : [{ k: 'Model', code: x.name }]),
          // What a warranty asks for.
          { k: 'Serial number', code: x.serial },
        ]}
      />
    </Subject>
  )
}
