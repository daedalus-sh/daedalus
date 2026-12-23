import { Ago } from '../../../../components/ago'
import { PART, PART_DETAIL, PART_ID, PART_NAME, PartPhoto } from '../../../../components/part'
import { Board, BoardGrid, Chip } from '../../../../components/viz'
import type { App, Telemetry } from '../../../../host/controller/generated'
import type { NodeSystemData } from '../../../../lib/dashboard/node-system'
import { bytes, DASH, num, pct } from '../../../../lib/format'
import { partMatching } from '../../../../lib/hardware/catalog'
import { Facts, Measures } from './facts'
import { EMPTY, LIST, MONO, NOTE, ROW, ROW_MAIN, ROW_SIDE } from './shared'

/* ── Graphics ─────────────────────────────────────────────────────────── */

/**
 * The card, its driver and the runtimes games load. Windows names a driver twice: its own
 * number (32.0.31041.1004) and the vendor's (Adrenalin 25.9.2), which is the one people track.
 */
export function NodeGraphicsView({ d }: { d: NodeSystemData }) {
  const t = d.telemetry
  if (t === null) return null
  // The discrete card first; an APU's own graphics is a footnote beside it.
  const gpus = [...t.gpus].sort((a, b) => (b.vram_total_bytes ?? 0) - (a.vram_total_bytes ?? 0))
  const main = gpus[0] ?? null
  const second = gpus[1] ?? null
  // Battle.net is not a .NET; Software makes the same correction.
  const runtimes = t.apps.filter((a) => a.kind === 'runtime' && !/^Battle\.net$/i.test(a.name))

  return (
    <BoardGrid>
      {main === null ? (
        <Board title="Graphics" span={12}>
          <p className={EMPTY}>
            {t.errors.find((e) => /display adapter/i.test(e)) ?? 'No graphics card was found.'}
          </p>
        </Board>
      ) : (
        <GpuBoard g={main} span={second === null ? 12 : 8} main />
      )}
      {second !== null ? <GpuBoard g={second} span={4} main={false} /> : null}

      <Board
        title={runtimes.length === 0 ? 'Runtimes' : `${num(runtimes.length)} runtimes`}
        span={12}
        aside={<span className={NOTE}>what games load</span>}
      >
        {t.app_count === null ? (
          <p className={EMPTY}>Comes with the next full report.</p>
        ) : runtimes.length === 0 ? (
          <p className={EMPTY}>None installed.</p>
        ) : (
          <ul className={LIST}>
            {[...runtimes].sort(byFamily).map((a) => (
              <li key={`${a.name}-${a.version ?? ''}`} className={ROW}>
                <span className={ROW_MAIN}>{a.name}</span>
                <span className={ROW_SIDE}>
                  {a.version !== null && <span className={MONO}>{a.version}</span>}
                  {a.installed_at !== null && (
                    <>
                      {', '}
                      <Ago at={a.installed_at} />
                    </>
                  )}
                </span>
              </li>
            ))}
          </ul>
        )}
      </Board>
    </BoardGrid>
  )
}

function GpuBoard({
  g,
  span,
  main,
}: {
  g: Telemetry['gpus'][number]
  span: 4 | 8 | 12
  main: boolean
}) {
  const part = partMatching('gpu', g.name)
  const used =
    g.vram_used_bytes !== null && g.vram_total_bytes !== null
      ? (g.vram_used_bytes / g.vram_total_bytes) * 100
      : null
  return (
    <Board
      title={main ? 'The card' : 'Also'}
      span={span}
      aside={
        g.driver_brand !== null ? (
          <Chip tone="info">{g.driver_brand}</Chip>
        ) : (
          <span className={NOTE}>{g.vendor ?? DASH}</span>
        )
      }
    >
      <div className={PART}>
        {part !== null && main && <PartPhoto part={part} />}
        <div className={PART_ID}>
          <strong className={PART_NAME}>{cleanGpu(g.name)}</strong>
          <span className={PART_DETAIL}>
            {g.vendor ?? 'Maker not read'}
            {g.vram_total_bytes !== null && `, ${bytes(g.vram_total_bytes)} of its own`}
            {!main && ', on the processor'}
          </span>
        </div>
      </div>
      {main && (
        <Measures
          items={[
            { k: 'Busy', v: pct(g.usage_pct, 0) },
            { k: 'Memory used', v: g.vram_used_bytes === null ? DASH : bytes(g.vram_used_bytes) },
            { k: 'Of', v: g.vram_total_bytes === null ? DASH : bytes(g.vram_total_bytes) },
            { k: 'Full', v: pct(used, 0) },
          ]}
        />
      )}
      <Facts
        rows={[
          {
            k: 'Driver',
            v: g.driver_brand === null ? DASH : g.driver_brand,
          },
          {
            k: 'Windows calls it',
            v: g.driver === null ? DASH : <span className={MONO}>{g.driver}</span>,
          },
          { k: 'Built', v: g.driver_date === null ? DASH : <Ago at={g.driver_date} /> },
        ]}
      />
    </Board>
  )
}

/** "AMD Radeon(TM) Graphics" → "AMD Radeon Graphics". */
function cleanGpu(name: string): string {
  return name
    .replace(/\((R|TM)\)/g, '')
    .replace(/\s+/g, ' ')
    .trim()
}

/** Visual C++ together, newest first; then .NET; then the rest by name. */
function byFamily(a: App, b: App): number {
  const fam = (x: App) =>
    /visual c\+\+/i.test(x.name)
      ? 0
      : /\.net/i.test(x.name)
        ? 1
        : /directx|vulkan/i.test(x.name)
          ? 2
          : 3
  const fa = fam(a)
  const fb = fam(b)
  if (fa !== fb) return fa - fb
  return a.name.localeCompare(b.name, undefined, { numeric: true }) * (fa === 0 ? -1 : 1)
}
