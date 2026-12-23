import type { ReactNode } from 'react'
import type { Telemetry } from '../../host/controller/generated'
import type { Dashboard } from '../../lib/client/computer'
import { bytes, DASH, num, pct, rate, temp } from '../../lib/format'
import { Ago } from '../ago'
import { CAPTION, EMPTY, LIST, ROW, ROW_MAIN, ROW_SIDE } from '../tokens'
import { Board, BoardGrid, Facts, Progress, Stat, StatStrip } from '../viz'

const WHY = {
  off: 'Readings are off for this computer.',
  minimal: 'Readings are minimal for this computer.',
  full: 'The first reading has not arrived yet.',
} as const

export function Machine({ d }: { d: Dashboard }) {
  const { status } = d
  const t = d.telemetry
  const share = (used?: number | null, of?: number | null) =>
    used == null || !of ? null : (used / of) * 100
  return (
    <>
      <StatStrip>
        <Stat label="Model" value={t?.machine.model ?? status.cpu} sub={t?.machine.manufacturer} />
        <Stat label="System" value={status.os_name} sub={`${status.os_version} · ${status.arch}`} />
        <Stat label="Processor" value={pct(t?.cpu.usage_pct)} sub={temp(t?.cpu.temperature_c)} />
        <Stat
          label="Memory"
          value={bytes(t?.memory.used_bytes)}
          sub={`of ${bytes(t?.memory.total_bytes ?? status.memory_bytes)}`}
        />
      </StatStrip>
      {t === null ? (
        <p className={EMPTY}>{WHY[d.telemetry_level]}</p>
      ) : (
        <BoardGrid>
          <Processor t={t} />
          <Board title="Disks">
            {t.disks.length === 0 && <p className={EMPTY}>None reported.</p>}
            {t.disks.map((x) => {
              const used = share(x.used_bytes, x.total_bytes)
              return (
                <div key={x.mount} className="flex flex-col gap-1.5">
                  <Row
                    name={x.name ?? x.mount}
                    side={`${bytes(x.free_bytes)} free of ${bytes(x.total_bytes)}`}
                  />
                  <Progress pct={used} tone={used !== null && used > 90 ? 'bad' : 'muted'} />
                </div>
              )
            })}
          </Board>
          <Items
            title="Graphics"
            rows={t.gpus.map((g) => [
              g.name,
              [pct(g.usage_pct), bytes(g.vram_used_bytes), temp(g.temperature_c)],
            ])}
          />
          <Items
            title="Temperatures"
            rows={[...t.temperatures]
              .sort((a, b) => b.celsius - a.celsius)
              .slice(0, 10)
              .map((x) => [x.label, [temp(x.celsius)]])}
          />
          <Items
            title="Busiest processes"
            aside={`${num(t.process_count)} running`}
            rows={[...t.processes]
              .sort((a, b) => (b.cpu_pct ?? 0) - (a.cpu_pct ?? 0))
              .slice(0, 12)
              .map((x) => [x.name, [pct(x.cpu_pct, 1), bytes(x.memory_bytes)]])}
          />
          <Items
            title="Network"
            aside="all of this computer's"
            rows={t.network.map((n) => [
              n.interface,
              [`${rate(n.rx_bps)} in`, `${rate(n.tx_bps)} out`],
            ])}
          />
          <SystemUpdates t={t} />
          {t.battery !== null && (
            <Board title="Battery">
              <Facts
                rows={[
                  { k: 'Charge', v: pct(t.battery.percent) },
                  { k: 'State', v: t.battery.charging === true ? 'Charging' : 'On battery' },
                  { k: 'Health', v: pct(t.battery.health_pct) },
                  { k: 'Cycles', v: num(t.battery.cycles) },
                  ...(t.battery.condition === null
                    ? []
                    : [{ k: 'Condition', v: t.battery.condition }]),
                  ...(t.battery.low_power === true ? [{ k: 'Low Power Mode', v: 'On' }] : []),
                ]}
              />
            </Board>
          )}
          {t.errors.length > 0 && (
            <Board title="Readings that failed" span={12}>
              {t.errors.map((e) => (
                <p key={e} className={CAPTION}>
                  {e}
                </p>
              ))}
            </Board>
          )}
        </BoardGrid>
      )}
    </>
  )
}

function Row({ name, side }: { name: string; side: ReactNode }) {
  return (
    <div className="flex min-w-0 items-baseline gap-2 text-ui">
      <span className={ROW_MAIN}>{name}</span>
      <span className={ROW_SIDE}>{side}</span>
    </div>
  )
}

function Items({
  title,
  aside,
  rows,
}: {
  title: string
  aside?: string
  rows: [string, string[]][]
}) {
  return (
    <Board title={title} aside={aside}>
      {rows.length === 0 && <p className={EMPTY}>None reported.</p>}
      <ul className={LIST}>
        {rows.map(([name, side], i) => (
          // Two processes may share a name.
          <li key={`${name}${String(i)}`} className={ROW}>
            <span className={ROW_MAIN}>{name}</span>
            <span className={ROW_SIDE}>{side.filter((s) => s !== DASH).join(' · ')}</span>
          </li>
        ))}
      </ul>
    </Board>
  )
}

function Processor({ t }: { t: Telemetry }) {
  const { cpu, memory: m } = t
  return (
    <Board title="Processor and memory">
      <Facts
        list
        rows={[
          { k: 'Processor', v: cpu.model ?? DASH },
          { k: 'Cores', v: `${num(cpu.cores)}, ${num(cpu.threads)} threads` },
          ...(cpu.load === null
            ? []
            : [{ k: 'Load', v: cpu.load.map((x) => x.toFixed(2)).join('  ') }]),
          { k: 'Memory free', v: bytes(m.available_bytes) },
          ...(m.compressed_bytes === null
            ? []
            : [{ k: 'Compressed', v: bytes(m.compressed_bytes) }]),
          ...(m.swap_total_bytes === null || m.swap_total_bytes === 0
            ? []
            : [{ k: 'Swap', v: `${bytes(m.swap_used_bytes)} of ${bytes(m.swap_total_bytes)}` }]),
        ]}
      />
    </Board>
  )
}

function SystemUpdates({ t }: { t: Telemetry }) {
  const u = t.updates
  return (
    <Board title="System updates" aside={u !== null && <Ago at={u.checked_at} />}>
      {u === null ? (
        <p className={EMPTY}>Not checked.</p>
      ) : u.error !== null ? (
        <p className={`${CAPTION} text-danger-ink`}>{u.error}</p>
      ) : (
        <>
          {u.reboot_pending === true && (
            <p className={CAPTION}>A restart is needed to finish installing updates.</p>
          )}
          {u.pending.length === 0 && <p className={EMPTY}>Up to date.</p>}
          <ul className={LIST}>
            {u.pending.map((x) => (
              <li key={x.title} className={ROW}>
                <span className={ROW_MAIN}>{x.title}</span>
                <span className={ROW_SIDE}>{bytes(x.size_bytes)}</span>
              </li>
            ))}
          </ul>
        </>
      )}
    </Board>
  )
}
