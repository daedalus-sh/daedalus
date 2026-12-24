import { Ago } from '../../../../components/ago'
import { Nothing } from '../../../../components/device/kit'
import { Level, LevelList } from '../../../../components/device/level'
import { useParts } from '../../../../components/hardware/use-parts'
import type { Telemetry } from '../../../../host/controller/generated'
import type { NodeSystemData } from '../../../../lib/dashboard/node-system'
import { bytes, cpuName, DASH, pct, temp } from '../../../../lib/format'
import { Facts, Named, Subject, Subjects } from './facts'
import { hot, ofTotal, share } from './shared'

/**
 * The cards and how they run. Windows names a driver twice: its own number (32.0.31041.1004)
 * and the maker's (Adrenalin 25.9.2), which is the one people follow.
 */
export function NodeGraphicsView({ d }: { d: NodeSystemData }) {
  const t = d.telemetry
  if (t === null) return null
  // The card first; the one inside the processor after it.
  const [main, ...rest] = [...t.gpus].sort(
    (a, b) => (b.vram_total_bytes ?? 0) - (a.vram_total_bytes ?? 0),
  )
  if (main === undefined) return <Nothing>No graphics card was read.</Nothing>
  return (
    <Subjects>
      <Card g={main} title="The card" />
      {rest.map((g, i) => (
        <Card key={`${g.name}-${String(i)}`} g={g} title="Also there" />
      ))}
    </Subjects>
  )
}

function Card({ g, title }: { g: Telemetry['gpus'][number]; title: string }) {
  const part = useParts().matching('gpu', g.name)
  const used = share(g.vram_used_bytes, g.vram_total_bytes)
  return (
    <Subject title={title} {...(g.vendor === null ? {} : { note: g.vendor })}>
      <Named
        large
        p={{
          id: g.name,
          kind: 'gpu',
          title: 'Graphics',
          part,
          said: g.name,
          name: part?.name ?? cpuName(g.name),
        }}
        detail={
          (part?.detail ?? '') ||
          (g.vram_total_bytes === null
            ? 'It shares the computer’s memory'
            : `${bytes(g.vram_total_bytes)} of its own`)
        }
      />
      {(g.usage_pct !== null || used !== null) && (
        <LevelList>
          {g.usage_pct !== null && (
            <Level name="Busy" value={pct(g.usage_pct)} share={g.usage_pct} />
          )}
          {used !== null && (
            <Level
              name="Memory"
              value={ofTotal(g.vram_used_bytes, g.vram_total_bytes)}
              share={used}
              low={hot(used)}
            />
          )}
        </LevelList>
      )}
      <Facts
        rows={[
          { k: 'Temperature', v: temp(g.temperature_c) },
          { k: 'Power', v: g.power_w === null ? DASH : `${g.power_w.toFixed(0)} W` },
          {
            k: 'Driver',
            v: g.driver_brand ?? g.driver,
            sub:
              g.driver_brand === null || g.driver === null
                ? undefined
                : `Windows calls it ${g.driver}`,
          },
          {
            k: 'Its driver is from',
            v: g.driver_date === null ? null : <Ago at={g.driver_date} />,
          },
        ]}
      />
    </Subject>
  )
}
