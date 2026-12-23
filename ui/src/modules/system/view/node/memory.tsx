import { Nothing } from '../../../../components/device/kit'
import { Level, LevelList } from '../../../../components/device/level'
import { BarList } from '../../../../components/viz'
import type { NodeSystemData } from '../../../../lib/dashboard/node-system'
import { bytes, num } from '../../../../lib/format'
import { Facts, Subject, Subjects } from './facts'
import { hot, ofTotal, share } from './shared'

/** A computer's memory: how much is free, where the overflow goes, and who holds most. */
export function NodeMemoryView({ d }: { d: NodeSystemData }) {
  const t = d.telemetry
  if (t === null) return null
  const m = t.memory
  const windows = d.node.os === 'windows'
  const used = share(m.used_bytes, m.total_bytes)
  const over = windows
    ? { name: 'Promised to programs', used: m.committed_bytes, of: m.commit_limit_bytes }
    : { name: 'Moved to the disk', used: m.swap_used_bytes, of: m.swap_total_bytes }
  const heaviest = t.processes
    .filter((p) => p.memory_bytes !== null)
    .sort((a, b) => (b.memory_bytes ?? 0) - (a.memory_bytes ?? 0))
    .slice(0, 10)
  return (
    <Subjects>
      <Subject title="Memory" note={bytes(m.total_bytes)}>
        <LevelList>
          <Level
            name="In use"
            value={ofTotal(m.used_bytes, m.total_bytes)}
            share={used}
            low={hot(used)}
          />
          {over.of !== null && over.of > 0 && (
            <Level
              name={over.name}
              value={ofTotal(over.used, over.of)}
              share={share(over.used, over.of)}
              low={windows && hot(share(over.used, over.of))}
            />
          )}
        </LevelList>
        {/* Free memory is spent on files and given back on demand: available is the one to read. */}
        <Facts
          rows={[
            {
              k: 'Available',
              v: bytes(m.available_bytes),
              sub: 'What a program can still have at once.',
            },
            { k: 'Kept for files', v: bytes(m.cached_bytes), sub: 'Given back when it is needed.' },
            { k: 'Compressed', v: bytes(m.compressed_bytes) },
            ...(windows ? [{ k: 'Page file', v: bytes(m.swap_total_bytes) }] : []),
          ]}
        />
      </Subject>
      <Subject
        title="Who uses most"
        note={t.process_count === null ? undefined : `${num(t.process_count)} programs run`}
      >
        {heaviest.length === 0 ? (
          <Nothing>No program was read.</Nothing>
        ) : (
          <BarList
            items={heaviest.map((p) => ({
              label: p.name,
              value: p.memory_bytes ?? 0,
              display: bytes(p.memory_bytes),
            }))}
            tone="muted"
          />
        )}
      </Subject>
    </Subjects>
  )
}
