import { Ago } from '../../../components/ago'
import { useCut } from '../../../components/cut'
import { TWO } from '../../../components/figure'
import { LogBoard } from '../../../components/logs'
import { MadeOf } from '../../../components/server/made-of'
import {
  CELL_MONO,
  CELL_NAME,
  CELL_QUIET,
  CELL_SUB,
  TABLE,
  TABLE_HEAD,
  TABLE_ROW,
} from '../../../components/table'
import { MONO } from '../../../components/tokens'
import { Chip, Facts, Section } from '../../../components/viz'
import { cn } from '../../../lib/cn'
import type { ZpoolFacts } from '../../../lib/dashboard/host-facts'
import { bytes, DASH, duration, num, pct } from '../../../lib/format'
import { poolName } from '../../../lib/pools'
import { SYSTEM_SNAPSHOT } from './shared'
import { Fills, holds, KeptAndLately, type Pools, StorageState } from './storage'
import { StoragePicture } from './storage-picture'

// Server › Storage: where everything is and what fills it, then each folder and each disk in full.

const GRID = cn(
  'grid items-center gap-x-6',
  'grid-cols-[minmax(0,1.2fr)_minmax(0,1fr)_7rem_7rem_6rem]',
  '@max-[50rem]/table:grid-cols-[minmax(0,1fr)_7rem_6rem]',
  '@max-[34rem]/table:grid-cols-[minmax(0,1fr)_6rem]',
)
const WIDE = '@max-[50rem]/table:hidden'
const MID = '@max-[34rem]/table:hidden'
const N = 'text-right tabular-nums'

export function PoolsView({ d }: { d: Pools }) {
  return (
    <>
      <StorageState d={d} />
      <StoragePicture d={d} />
      <Fills d={d} />
      <KeptAndLately d={d} />
      <Folders d={d} />
      <div className={cn(TWO, 'mt-11')}>
        {d.pools.map((p) => (
          <PoolFacts key={p.name} p={p} name={poolName(p, d.datasets)} />
        ))}
      </div>
      <LogBoard
        source={{ unit: 'zfs-converge.service' }}
        title="What set up the disks wrote"
        neighbours={[
          SYSTEM_SNAPSHOT,
          {
            source: { unit: 'zfs-scrub.service' },
            label: 'Look for errors',
            role: 'reads every block once a month',
            note: 'Quiet unless it finds something. When it stops running at all, a mail comes.',
          },
        ]}
      />
      <MadeOf of="storage" />
    </>
  )
}

/** Every dataset, the largest first. */
function Folders({ d }: { d: Pools }) {
  const rows = [...d.datasets].sort((a, b) => b.usedBytes - a.usedBytes)
  const { shown, more } = useCut(rows, 8)
  const disk = (name: string) => {
    const pool = name.split('/')[0] ?? ''
    return poolName({ name: pool }, d.datasets)
  }
  return (
    <Section
      title="Everything kept"
      note={`${num(rows.length)} places, and ${bytes(d.snapshotBytes)} in ${num(d.snapshots)} older moments`}
      className="mt-11"
    >
      <ul className={TABLE} aria-label="Everything kept">
        <li aria-hidden="true" className={cn(GRID, TABLE_HEAD)}>
          <span>What</span>
          <span className={WIDE}>On</span>
          <span className={cn(N, MID)}>Older moments</span>
          <span className={cn(N, WIDE)}>They take</span>
          <span className={N}>In all</span>
        </li>
        {shown.map((x) => (
          <li key={x.name} className={cn(GRID, TABLE_ROW)}>
            <span className="min-w-0">
              <span className={cn(CELL_NAME, 'block')}>
                {x.name.split('/').length > 2
                  ? `Copy of ${holds(x.name).toLowerCase()}`
                  : holds(x.name)}
              </span>
              <span className={cn(CELL_MONO, 'block')} title={x.name}>
                {x.name}
              </span>
              <span className={cn(CELL_SUB, 'hidden @max-[34rem]/table:block')}>
                {x.snapshots === 0
                  ? 'No older moments'
                  : `${num(x.snapshots)} older moments, ${bytes(x.snapshotBytes)}`}
              </span>
            </span>
            <span className={cn(CELL_QUIET, WIDE)}>{disk(x.name)}</span>
            <span className={cn(CELL_QUIET, N, MID)}>
              {x.snapshots === 0 ? 'None' : num(x.snapshots)}
            </span>
            <span className={cn(CELL_QUIET, N, WIDE)}>
              {x.snapshots === 0 ? DASH : bytes(x.snapshotBytes)}
            </span>
            <span className={cn(N, 'text-foreground')}>{bytes(x.usedBytes)}</span>
          </li>
        ))}
      </ul>
      {more}
      <p className="explain">
        An older moment keeps what was changed or deleted since. A place with none is not kept back
        in time: its files can be made or fetched again.
      </p>
    </Section>
  )
}

function PoolFacts({ p, name }: { p: ZpoolFacts; name: string }) {
  const s = p.scrub
  return (
    <Section
      title={name}
      note={<span className={MONO}>{p.name}</span>}
      aside={p.health === 'ONLINE' ? undefined : <Chip tone="bad">{p.health}</Chip>}
    >
      <Facts
        list
        rows={[
          { k: 'Used', v: `${bytes(p.allocBytes)}, ${pct(p.capacityPct)}` },
          { k: 'Free', v: bytes(p.freeBytes) },
          { k: 'In pieces', v: pct(p.fragPct) },
          ...p.vdevs.map((v) => ({
            k: v.name.startsWith('mirror') ? 'Its two copies' : 'Its disk',
            v:
              v.state === 'ONLINE' ? (
                <span title={v.name}>Working</span>
              ) : (
                <Chip tone="warn">{v.state ?? 'Not known'}</Chip>
              ),
          })),
          {
            k: 'Looked for errors',
            v:
              s === null ? (
                'Never'
              ) : s.endedAt === null ? (
                'It is looking'
              ) : (
                <Ago at={s.endedAt * 1000} />
              ),
          },
          ...(s === null
            ? []
            : [
                {
                  k: 'Found',
                  v:
                    (s.errors ?? 0) === 0 ? (
                      'None'
                    ) : (
                      <Chip tone="bad">{`${num(s.errors)} errors`}</Chip>
                    ),
                },
                {
                  k: 'It took',
                  v:
                    s.startedAt === null || s.endedAt === null
                      ? DASH
                      : `${duration(s.endedAt - s.startedAt)} for ${bytes(s.examined)}`,
                },
              ]),
        ]}
      />
      <p className="explain">
        Once a month everything is read once: it is the only way to find a file that went bad and
        that nobody opened. With two copies the bad one is repaired from the good one; with one disk
        it can only be told.
      </p>
    </Section>
  )
}
