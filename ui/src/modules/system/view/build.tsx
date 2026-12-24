import { Plug } from 'lucide-react'
import type { ReactNode } from 'react'
import { useCut } from '../../../components/cut'
import { TWO } from '../../../components/figure'
import { AllLink } from '../../../components/home/rows'
import { LogBoard } from '../../../components/logs'
import { PageState } from '../../../components/parts'
import { useDisks } from '../../../components/server/reads'
import { MONO } from '../../../components/tokens'
import { BarList, Dot, Facts, Section } from '../../../components/viz'
import { cpuName, DASH, num, pct, shortVendor, temp } from '../../../lib/format'
import { partMatching } from '../../../lib/hardware/catalog'
import { dated } from '../../../lib/home'
import type { SystemData } from '../data'
import { DiskDrawing, diskName, diskPhoto } from './disk-model'
import { HOST_READERS, PARTS } from './shared'

// Server › System › Hardware: every part with its picture, and what each says of itself now.

type Build = Extract<SystemData, { tab: 'build' }>
type Photo = { src: string; width: number; height: number } | null

export function BuildView({ d }: { d: Build }) {
  const hw = d.hardware
  const board = hw.board
  const spin = d.fans.filter((f) => f.rpm > 0)
  const idle = d.fans.filter((f) => f.rpm <= 0)
  const slot = hw.memory
  const first = slot.modules[0]
  const disks = useDisks().value?.disks ?? []
  const volts = useCut(d.volts, 5)
  const models = [...new Set(disks.map((x) => x.model))]
  return (
    <>
      <PageState>
        <span className="inline-flex items-center gap-2">
          <Dot state={spin.length > 0 || d.fans.length === 0 ? 'ok' : 'bad'} />
          {[
            d.cpu.tempC === null ? null : `Processor ${temp(d.cpu.tempC)}`,
            d.gpu.packageWatts === null
              ? null
              : `uses ${num(Math.round(d.gpu.packageWatts))}\u00a0W`,
            d.fans.length === 0
              ? null
              : spin.length === 0
                ? 'no fan turns'
                : `fan at ${num(spin[0]?.rpm)} rpm`,
          ]
            .filter((x) => x !== null)
            .join(', ')}
        </span>
      </PageState>
      <div className="flex flex-col gap-11">
        <ul className="m-0 grid list-none grid-cols-3 gap-x-5 gap-y-7 p-0 @max-[44rem]/page:grid-cols-2 max-rail:gap-x-3">
          <Tile
            photo={partMatching('cpu', hw.cpu.model)?.photo ?? null}
            name={partMatching('cpu', hw.cpu.model)?.name ?? cpuName(hw.cpu.model)}
            what={`${num(hw.cpu.cores)} cores, ${temp(d.cpu.tempC)}`}
          />
          <Tile
            photo={PARTS.memory.photo}
            name={`${num(slot.totalGb)} GB ${PARTS.memory.name}`}
            what={`${first?.type ?? 'Memory'}, ${num(slot.populated)} of ${num(slot.slots)} slots`}
          />
          <Tile
            photo={partMatching('board', board.model)?.photo ?? null}
            name={partMatching('board', board.model)?.name ?? board.model ?? 'Motherboard'}
            what={`Firmware ${board.bios.version ?? DASH}`}
          />
          <Tile
            photo={PARTS.cooler.photo}
            name={PARTS.cooler.name}
            what={spin.length === 0 ? 'Does not turn' : `${num(spin[0]?.rpm)} rpm`}
          />
          {models.map((m) => {
            const mine = disks.filter((x) => x.model === m)
            const warm = Math.max(0, ...mine.map((x) => x.temperature ?? 0))
            return (
              <Tile
                key={m ?? 'disk'}
                photo={diskPhoto(m)}
                drawing={
                  <DiskDrawing
                    turns={(mine[0]?.rotationRate ?? 0) > 0}
                    className="h-full max-w-full"
                  />
                }
                name={`${mine.length > 1 ? `${num(mine.length)} ` : ''}${diskName(m)}`}
                what={warm === 0 ? 'Disk' : `${num(warm)}°`}
              />
            )
          })}
          <Tile photo={PARTS.case.photo} name={PARTS.case.name} what="The case" />
          <Tile
            photo={PARTS.psu.photo}
            name={PARTS.psu.name}
            what={`Power supply, ${PARTS.psu.specs[0]?.v ?? ''}`}
          />
        </ul>
        <div className={TWO}>
          <Section title="Processor">
            <Facts
              list
              rows={[
                { k: 'Busy', v: pct(d.cpu.usagePct) },
                {
                  k: 'Speed now',
                  v: ghz(d.cpu.frequencyMhz),
                },
                { k: 'At most', v: ghz(hw.cpu.maxMhz) },
                { k: 'Cores', v: `${num(hw.cpu.cores)}, for ${num(hw.cpu.threads)} at once` },
                { k: 'Socket', v: hw.cpu.socket ?? DASH },
              ]}
            />
          </Section>
          <Section title="Graphics">
            <Facts
              list
              rows={[
                { k: 'Chip', v: 'Intel UHD 770, in the processor' },
                { k: 'Used by', v: clients(d.gpu.clients) },
                {
                  k: 'Busiest part',
                  v:
                    d.gpu.busiestEngine === null
                      ? DASH
                      : `${d.gpu.busiestEngine.name}, ${pct(d.gpu.busiestEngine.pct)}`,
                },
                {
                  k: 'Speed now',
                  v: d.gpu.frequencyMhz === 0 ? 'Asleep' : ghz(d.gpu.frequencyMhz),
                },
                { k: 'Uses', v: watts(d.gpu.powerWatts) },
                { k: 'With the processor', v: watts(d.gpu.packageWatts) },
              ]}
            />
            <p className="explain">
              It converts films and recognises photos. When nothing needs it, it sleeps and uses
              nothing.
            </p>
          </Section>
          <Section title="Fans">
            <Facts
              list
              rows={[
                ...spin.map((f) => ({ k: f.label, v: `${num(f.rpm)} rpm` })),
                {
                  k: 'Fan plugs',
                  v:
                    d.fans.length === 0
                      ? 'No sensor answers'
                      : `${num(spin.length)} of ${num(d.fans.length)} used`,
                },
              ]}
            />
            {idle.length > 0 && (
              <p className="m-0 mt-3 text-muted-foreground text-note">
                {`Nothing in: ${idle.map((f) => f.label).join(', ')}.`}
              </p>
            )}
          </Section>
          <Section title="Voltages">
            <div>
              <Facts
                list
                rows={volts.shown.map((v) => ({ k: v.label, v: `${v.value.toFixed(2)} V` }))}
              />
              {volts.more}
            </div>
            <p className="explain">
              What arrives on the motherboard. The power supply itself reports nothing, but one that
              begins to fail shows here first.
            </p>
          </Section>
          <Section
            title="Motherboard"
            aside={
              <AllLink
                to={{
                  to: '/c/$category',
                  params: { category: 'system' },
                  search: { tab: 'board' },
                }}
              >
                Firmware
              </AllLink>
            }
          >
            <Facts
              list
              rows={[
                { k: 'Model', v: board.model ?? DASH },
                { k: 'Made by', v: shortVendor(board.vendor) },
                { k: 'Revision', v: board.version ?? DASH },
                { k: 'Firmware', v: board.bios.version ?? DASH },
                { k: 'Firmware from', v: dated(board.bios.date) },
                { k: 'Firmware by', v: shortVendor(board.bios.vendor) },
              ]}
            />
          </Section>
          <Section title="Heat on the motherboard">
            <BarList
              items={d.temps.map((t) => ({
                label: t.label,
                value: t.value,
                display: `${t.value.toFixed(0)}°`,
              }))}
              max={100}
              empty="No sensor answers"
            />
          </Section>
          <Section title="Memory slots">
            <Facts
              list
              rows={[
                ...slot.modules.map((m) => ({
                  k: (m.locator ?? 'Slot').replace(/^Controller\d+-DIMM/, 'Slot '),
                  v: `${num(m.sizeGb)} GB ${m.type ?? ''}, ${num(m.speedMts)} MT/s${m.rank === null ? '' : `, rank ${num(m.rank)}`}`,
                })),
                { k: 'Part number', v: <span className={MONO}>{first?.partNumber ?? DASH}</span> },
                {
                  k: 'Room for',
                  v:
                    slot.maxCapacityGb === null || slot.totalGb === null
                      ? DASH
                      : `${num(slot.maxCapacityGb - slot.totalGb)} GB more`,
                },
              ]}
            />
          </Section>
          <Section title="Case">
            <Facts list rows={PARTS.case.specs} />
          </Section>
          <Section title="Cooler">
            <Facts list rows={PARTS.cooler.specs} />
          </Section>
          <Section title="Power supply">
            <Facts list rows={PARTS.psu.specs} />
          </Section>
        </div>
      </div>
      <LogBoard
        source={{ unit: 'daedalus-system-snapshot.service' }}
        title="What read the hardware wrote"
        neighbours={HOST_READERS}
      />
    </>
  )
}

const ghz = (mhz: number | null) => (mhz === null ? DASH : `${(mhz / 1000).toFixed(1)} GHz`)
const watts = (w: number | null) => (w === null ? DASH : w === 0 ? 'Nothing' : `${w.toFixed(1)} W`)
const clients = (n: number | null) =>
  n === null ? DASH : n === 1 ? '1 program' : `${num(n)} programs`

/** One part: its picture on a quiet ground, its name, and one line. */
function Tile({
  photo,
  drawing,
  name,
  what,
}: {
  photo: Photo
  /** What stands there without a photo. */
  drawing?: ReactNode
  name: string
  what: ReactNode
}) {
  return (
    <li className="min-w-0">
      <div className="flex h-36 items-center justify-center rounded-xl bg-raised p-5 max-rail:h-28 max-rail:p-3">
        {photo === null ? (
          (drawing ?? <Plug aria-hidden="true" strokeWidth={1.25} className="size-10 text-faint" />)
        ) : (
          <img
            src={photo.src}
            alt=""
            width={photo.width}
            height={photo.height}
            className="h-auto max-h-full w-auto max-w-full object-contain"
          />
        )}
      </div>
      <p
        className="m-0 mt-2.5 truncate font-semibold text-body max-rail:line-clamp-2 max-rail:whitespace-normal"
        title={name}
      >
        {name}
      </p>
      <p className="m-0 truncate text-muted-foreground text-note tabular-nums">{what}</p>
    </li>
  )
}
