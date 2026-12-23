import { DISK_MODEL } from '../../../../components/part'
import { MONO_FACE } from '../../../../components/tokens'
import { Board, BoardGrid, Chip, Progress } from '../../../../components/viz'
import type { Drive, Telemetry } from '../../../../host/controller/generated'
import { cn } from '../../../../lib/cn'
import type { NodeSystemData } from '../../../../lib/dashboard/node-system'
import { bytes, DASH, num, pct } from '../../../../lib/format'
import type { Tone } from '../../../../lib/tone'
import { Facts, Measures } from './facts'
import {
  EMPTY,
  hours,
  LIST,
  loadTone,
  MONO,
  NOTE,
  ofTotal,
  ROW,
  ROW_MAIN,
  SUB,
  share,
} from './shared'

/* ── Disks ────────────────────────────────────────────────────────────── */

function healthChip(h: string | null): { tone: Tone; label: string } {
  switch (h) {
    case 'healthy':
    case 'verified':
      return { tone: 'ok', label: 'Healthy' }
    case 'warning':
      return { tone: 'warn', label: 'Warning' }
    case 'unhealthy':
    case 'failing':
      return { tone: 'bad', label: 'Failing' }
    case 'not supported':
      return { tone: 'muted', label: 'Does not say' }
    default:
      return { tone: 'muted', label: 'Not read' }
  }
}

/** The volumes on a drive, matched by the mounts reported on it. */
function volumesOf(drive: Drive, t: Telemetry) {
  return t.disks.filter((v) => drive.volumes.includes(v.mount))
}

function VolumeRows({ volumes }: { volumes: Telemetry['disks'] }) {
  return (
    <ul className={LIST}>
      {volumes.map((v) => {
        // What is not free: on a Mac the used figure is of one part of the disk alone.
        const used =
          v.free_bytes === null || v.total_bytes === null
            ? v.used_bytes
            : v.total_bytes - v.free_bytes
        const p = share(used, v.total_bytes)
        return (
          <li key={v.mount} className={`${ROW} flex-wrap`}>
            <span className={cn(ROW_MAIN, 'flex items-baseline gap-2')}>
              <span className={cn(MONO, 'font-medium')}>{v.mount}</span>
              <span className={NOTE}>
                {[v.mount.endsWith(v.name ?? '') ? null : v.name, v.fs].filter(Boolean).join(', ')}
              </span>
            </span>
            <span className={'flex flex-none items-center gap-3 text-ui text-muted-foreground'}>
              <span className="w-20 flex-none">
                <Progress pct={p} tone={loadTone(p)} />
              </span>
              <span className="tabular-nums">
                {ofTotal(used, v.total_bytes)}
                {p !== null && `, ${pct(p)}`}
              </span>
            </span>
          </li>
        )
      })}
    </ul>
  )
}

/** One board a drive: what it is, how it wears, and the volumes on it. A Mac says only whether SMART is verified. */
export function NodeDisksView({ d }: { d: NodeSystemData }) {
  const t = d.telemetry
  if (t === null) return null
  const onDrives = new Set(t.drives.flatMap((x) => x.volumes))
  const loose = t.disks.filter((v) => !onDrives.has(v.mount))

  return (
    <BoardGrid>
      {t.drives.map((drive, i) => {
        const h = healthChip(drive.health)
        const vols = volumesOf(drive, t)
        const ssd = drive.kind === 'ssd' || drive.bus === 'nvme'
        return (
          <Board
            key={`${drive.name}-${String(i)}`}
            title={drive.bus === null ? `Drive ${String(i + 1)}` : drive.bus.toUpperCase()}
            span={t.drives.length === 1 ? 12 : t.drives.length === 2 ? 6 : 4}
            // Healthy is a quiet word; only a verdict that differs is a chip.
            aside={
              h.tone === 'ok' ? (
                <span className={NOTE}>{h.label}</span>
              ) : (
                <Chip tone={h.tone}>{h.label}</Chip>
              )
            }
          >
            <div className="flex min-w-0 flex-col items-start gap-1 pb-1">
              <strong className={DISK_MODEL}>{drive.name || '?'}</strong>
              <span className="text-note text-subdued">
                {drive.kind === null
                  ? ssd
                    ? 'Solid state'
                    : 'Drive'
                  : drive.kind === 'ssd'
                    ? 'Solid state'
                    : 'Hard disk'}
                {drive.size_bytes !== null && `, ${bytes(drive.size_bytes)}`}
                {drive.removable === true && ', removable'}
                {drive.firmware !== null && `, firmware ${drive.firmware}`}
              </span>
              {/* The one line here that is never read and always needed: it is
                  what an RMA asks for. Only the full document carries it. */}
              {drive.serial !== null && (
                <span className={cn(MONO_FACE, 'text-note text-muted-foreground')}>
                  {drive.serial}
                </span>
              )}
            </div>

            <Measures
              items={[
                {
                  k: 'Temperature',
                  v: drive.temperature_c === null ? DASH : `${drive.temperature_c.toFixed(0)}°`,
                },
                { k: 'Powered on', v: hours(drive.power_on_hours) },
                {
                  k: ssd ? 'Life used' : 'Wear',
                  v: pct(drive.wear_pct),
                },
              ]}
            />

            {(drive.read_errors !== null || drive.write_errors !== null) && (
              <h4 className={SUB}>Errors</h4>
            )}
            <Facts
              rows={[
                { k: 'Read errors', v: num(drive.read_errors) },
                { k: 'Write errors', v: num(drive.write_errors) },
              ]}
            />

            {vols.length > 0 && (
              <>
                <h4 className={SUB}>On it</h4>
                <VolumeRows volumes={vols} />
              </>
            )}
          </Board>
        )
      })}

      {(loose.length > 0 || t.drives.length === 0) && (
        <Board
          title={t.drives.length === 0 ? 'Volumes' : 'Other volumes'}
          span={12}
          aside={<span className={NOTE}>{num(loose.length)} mounted</span>}
        >
          {loose.length === 0 ? (
            <p className={EMPTY}>No volumes reported.</p>
          ) : (
            <VolumeRows volumes={loose} />
          )}
        </Board>
      )}
    </BoardGrid>
  )
}
