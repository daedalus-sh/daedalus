import { BarList, Board, BoardGrid, Progress } from '../../../../components/viz'
import type { NodeSystemData } from '../../../../lib/dashboard/node-system'
import { bytes, DASH, num } from '../../../../lib/format'
import { Facts, Measures } from './facts'
import { EMPTY, LIST, loadTone, MONO, NOTE, ROW, ROW_MAIN, ROW_SIDE, SUB, share } from './shared'

/* ── Memory ───────────────────────────────────────────────────────────── */

/** A computer's memory: how much is free, the sticks behind it, where the overflow goes, who holds most. */
export function NodeMemoryView({ d }: { d: NodeSystemData }) {
  const f = nodeMemoryFacts({ d })
  if (f === null) return null

  return (
    <BoardGrid>
      <MemoryBoard f={f} />

      <TheModulesBoard f={f} />

      <HeaviestProcessesBoard f={f} />
    </BoardGrid>
  )
}

/** What the page's boards read. */
function nodeMemoryFacts({ d }: { d: NodeSystemData }) {
  const { node } = d
  const t = d.telemetry
  if (t === null) return null
  const m = t.memory
  const heaviest = [...t.processes]
    .filter((p) => p.memory_bytes !== null)
    .sort((a, b) => (b.memory_bytes ?? 0) - (a.memory_bytes ?? 0))
    .slice(0, 10)
  const first = m.modules[0]
  const soldered = m.slots === 0
  const usedPct = share(m.used_bytes, m.total_bytes)
  return { d, node, t, m, heaviest, first, soldered, usedPct }
}

type NodeMemoryFacts = NonNullable<ReturnType<typeof nodeMemoryFacts>>

const HEADLINE = 'm-0 text-section text-foreground tabular-nums font-semibold'

function MemoryBoard({ f }: { f: NodeMemoryFacts }) {
  const { m, usedPct } = f
  return (
    <Board
      title="Memory"
      span={8}
      aside={<span className={NOTE}>{bytes(m.total_bytes)} total</span>}
    >
      {/* Free memory is spent on cache and given back on demand: available is the one to read. */}
      <div className="flex flex-col gap-1.5">
        <span className="text-note text-muted-foreground">Available</span>
        <p className={HEADLINE}>{bytes(m.available_bytes)}</p>
      </div>
      <Progress pct={usedPct} tone={loadTone(usedPct)} />
      <Measures
        items={[
          { k: 'Used', v: bytes(m.used_bytes) },
          { k: 'File cache', v: bytes(m.cached_bytes) },
          { k: 'Compressed', v: bytes(m.compressed_bytes) },
        ]}
      />
      <Panel f={f} />
    </Board>
  )
}

function TheModulesBoard({ f }: { f: NodeMemoryFacts }) {
  const { m, first, soldered } = f
  return (
    <Board
      title="Memory sticks"
      span={4}
      aside={
        <span className={NOTE}>
          {m.slots === null
            ? DASH
            : soldered
              ? 'soldered'
              : `${num(m.modules.length)} of ${num(m.slots)} slots`}
        </span>
      }
    >
      <Facts
        rows={[
          {
            k: 'Installed',
            v:
              m.total_bytes === null ? DASH : `${bytes(m.total_bytes)} ${first?.kind ?? ''}`.trim(),
          },
          {
            k: 'Speed',
            v: first?.speed_mts == null ? DASH : `${num(first.speed_mts)} MT/s`,
          },
          {
            k: 'Part',
            v: <span className={MONO}>{first?.part_number ?? first?.manufacturer ?? DASH}</span>,
          },
          {
            k: 'Room left',
            v: soldered
              ? 'None: soldered'
              : m.max_capacity_bytes === null || m.total_bytes === null || m.slots === null
                ? DASH
                : `${bytes(m.max_capacity_bytes - m.total_bytes)} in ${num(m.slots - m.modules.length)} slots`,
          },
        ]}
      />
      {m.modules.length > 1 && (
        <>
          <h4 className={SUB}>Slots</h4>
          <ul className={LIST}>
            {m.modules.map((x, i) => (
              <li key={`${x.locator ?? '?'}-${String(i)}`} className={ROW}>
                <span className={ROW_MAIN}>{x.locator ?? `#${String(i + 1)}`}</span>
                <span className={ROW_SIDE}>{bytes(x.size_bytes)}</span>
                <span className={ROW_SIDE}>
                  {x.speed_mts === null ? DASH : `${num(x.speed_mts)} MT/s`}
                </span>
              </li>
            ))}
          </ul>
        </>
      )}
    </Board>
  )
}

function Panel({ f }: { f: NodeMemoryFacts }) {
  const { node, m } = f
  return (
    <>
      <h4 className={SUB}>{node.os === 'windows' ? 'Promised to programs' : 'Swap'}</h4>
      {node.os === 'windows' ? (
        <>
          <Progress
            pct={share(m.committed_bytes, m.commit_limit_bytes)}
            tone={loadTone(share(m.committed_bytes, m.commit_limit_bytes))}
          />
          <Measures
            items={[
              { k: 'Promised', v: bytes(m.committed_bytes) },
              { k: 'Limit', v: bytes(m.commit_limit_bytes) },
              { k: 'Page file', v: bytes(m.swap_total_bytes) },
            ]}
          />
        </>
      ) : (
        <>
          <Progress
            pct={share(m.swap_used_bytes, m.swap_total_bytes)}
            tone={(m.swap_used_bytes ?? 0) > 0 ? 'warn' : 'muted'}
          />
          <Measures
            items={[
              { k: 'In use', v: bytes(m.swap_used_bytes) },
              { k: 'Size', v: bytes(m.swap_total_bytes) },
            ]}
          />
        </>
      )}
    </>
  )
}

function HeaviestProcessesBoard({ f }: { f: NodeMemoryFacts }) {
  const { t, heaviest } = f
  return (
    <Board title="Who uses most" span={12}>
      {t.processes.length === 0 ? (
        <p className={EMPTY}>Nothing reported.</p>
      ) : (
        <BarList
          items={heaviest.map((p) => ({
            label: p.name,
            value: p.memory_bytes ?? 0,
            display: bytes(p.memory_bytes),
          }))}
          tone="muted"
          empty="Nothing reported."
        />
      )}
    </Board>
  )
}
