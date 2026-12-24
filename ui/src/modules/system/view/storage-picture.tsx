import { House } from 'lucide-react'
import type { ReactNode } from 'react'
import { PartDrawing } from '../../../components/hardware/drawing'
import { useParts } from '../../../components/hardware/use-parts'
import { useNow } from '../../../components/poll'
import { useBackups, useDisks } from '../../../components/server/reads'
import { Progress } from '../../../components/viz'
import { cn } from '../../../lib/cn'
import type { ZpoolFacts } from '../../../lib/dashboard/host-facts'
import { bytes } from '../../../lib/format'
import type { Parts } from '../../../lib/hardware/parts'
import { FULL, poolName } from '../../../lib/pools'
import { agoOf, holds, type Pools, useCopied } from './storage'

// Where everything is and where its copy goes: each disk, the way between them, and the one that is missing.

/** The disks of a pool: the drives its parts name, or those that go round for a mirror. */
function photosOf(
  parts: Parts,
  pool: ZpoolFacts,
  disks: { model: string | null; rotationRate: number | null }[],
) {
  const names = pool.vdevs.map((v) => v.name).join(' ')
  const plain = (s: string) => s.replace(/[^A-Za-z0-9]/g, '').toLowerCase()
  const named = disks.filter((x) => x.model !== null && plain(names).includes(plain(x.model)))
  const mine = named.length > 0 ? named : disks.filter((x) => (x.rotationRate ?? 0) > 0)
  return mine.map((x) => ({
    photo: parts.matching('disk', x.model)?.photo ?? null,
    turns: (x.rotationRate ?? 0) > 0,
  }))
}

export function StoragePicture({ d }: { d: Pools }) {
  const now = useNow(true)
  const disks = useDisks().value?.disks ?? []
  const copied = useCopied()
  const pairs = useBackups().value?.pairs ?? []
  const from = pairs[0]?.source.split('/')[0]
  const source = d.pools.find((p) => p.name === from) ?? d.pools[0]
  const rest = d.pools.filter((p) => p !== source)
  if (source === undefined) return null
  return (
    <div className="mb-11 flex items-stretch gap-x-7 @max-[60rem]/page:flex-col @max-[60rem]/page:gap-y-2">
      <Pool p={source} d={d} disks={disks} />
      {rest.map((p) => (
        <div key={p.name} className="contents">
          <Way
            over={copied.any ? 'Every hour' : 'Never'}
            under={copied.at !== null && now !== null ? agoOf(copied.at, now) : undefined}
            none={!copied.any}
            late={copied.late}
          />
          <Pool p={p} d={d} disks={disks} />
        </div>
      ))}
      <Way over="Never" none />
      <Place
        picture={
          <span className="grid size-32 place-items-center rounded-2xl border border-faint border-dashed text-faint @max-[60rem]/page:size-16 @max-[60rem]/page:rounded-xl">
            <House
              strokeWidth={1.25}
              className="size-9 @max-[60rem]/page:size-6"
              aria-hidden="true"
            />
          </span>
        }
        name="Outside the house"
      >
        <p className="m-0">No copy</p>
        <p className="m-0">A fire or a thief takes both</p>
      </Place>
    </div>
  )
}

function Place({
  picture,
  name,
  children,
}: {
  picture: ReactNode
  name: string
  children: ReactNode
}) {
  return (
    <div className="w-[212px] flex-none @max-[60rem]/page:flex @max-[60rem]/page:w-full @max-[60rem]/page:items-center @max-[60rem]/page:gap-5">
      <div className="flex h-32 items-center @max-[60rem]/page:h-20 @max-[60rem]/page:w-28 @max-[60rem]/page:flex-none @max-[60rem]/page:justify-center">
        {picture}
      </div>
      <div className="min-w-0 flex-1 text-muted-foreground text-ui tabular-nums">
        <p className="m-0 mt-3.5 mb-0.5 text-[1.125rem] font-semibold text-foreground @max-[60rem]/page:mt-0">
          {name}
        </p>
        {children}
      </div>
    </div>
  )
}

function Pool({
  p,
  d,
  disks,
}: {
  p: ZpoolFacts
  d: Pools
  disks: { model: string | null; rotationRate: number | null }[]
}) {
  const photos = photosOf(useParts(), p, disks)
  const biggest = d.datasets
    .filter((x) => x.name.split('/').length === 2 && x.name.startsWith(`${p.name}/`))
    .slice(0, 2)
    .map((x) => holds(x.name))
  const pair = photos.length === 2
  return (
    <Place
      name={poolName(p, d.datasets)}
      picture={
        <span className="flex items-center">
          {photos.map(({ photo, turns }, i) => {
            const over = i > 0 && '-ml-10 @max-[60rem]/page:-ml-8'
            return photo === null ? (
              <PartDrawing
                kind="disk"
                // biome-ignore lint/suspicious/noArrayIndexKey: two of one model are the same picture.
                key={i}
                turns={turns}
                className={cn(
                  turns ? 'h-32 w-auto @max-[60rem]/page:h-20' : 'w-[150px] @max-[60rem]/page:w-28',
                  over,
                )}
              />
            ) : (
              <img
                // biome-ignore lint/suspicious/noArrayIndexKey: two of one model are the same picture.
                key={i}
                src={photo.src}
                width={photo.width}
                height={photo.height}
                alt=""
                className={cn(
                  'h-auto w-auto object-contain',
                  photo.height > photo.width
                    ? 'max-h-32 @max-[60rem]/page:max-h-20'
                    : 'max-w-[150px] @max-[60rem]/page:max-w-28',
                  over,
                )}
              />
            )
          })}
        </span>
      }
    >
      <p className="m-0">{`${bytes(p.allocBytes)} of ${bytes(p.sizeBytes)}`}</p>
      <div className="my-2 max-w-[190px] @max-[60rem]/page:max-w-none">
        <Progress
          pct={p.capacityPct}
          {...(p.capacityPct > FULL ? { tone: 'warn' as const } : {})}
        />
      </div>
      <p className="m-0">
        {p.health !== 'ONLINE' ? (
          <span className="text-danger-ink">{`It has a fault: ${p.health.toLowerCase()}`}</span>
        ) : pair ? (
          'Two disks with the same on both'
        ) : (
          biggest
            .map((x, i) => (i === 0 ? x : x.charAt(0).toLowerCase() + x.slice(1)))
            .join(' and ')
        )}
      </p>
    </Place>
  )
}

/** The way a copy goes: across, or down where the places stand under each other. */
function Way({
  over,
  under,
  none = false,
  late = false,
}: {
  over: string
  under?: string | undefined
  none?: boolean
  late?: boolean
}) {
  return (
    <div className="relative h-32 min-w-0 flex-1 text-center text-note @max-[60rem]/page:flex @max-[60rem]/page:h-11 @max-[60rem]/page:w-28 @max-[60rem]/page:flex-none @max-[60rem]/page:items-center @max-[60rem]/page:justify-center">
      <span
        aria-hidden="true"
        className={cn(
          'absolute top-16 right-0 left-0 border-t @max-[60rem]/page:top-0 @max-[60rem]/page:right-auto @max-[60rem]/page:bottom-0 @max-[60rem]/page:left-1/2 @max-[60rem]/page:border-t-0 @max-[60rem]/page:border-l',
          none ? 'border-faint border-dashed' : 'border-(--chart-1)',
        )}
      />
      {!none && (
        <span
          aria-hidden="true"
          className="absolute top-[60px] right-0 size-2 rotate-45 border-(--chart-1) border-t border-r @max-[60rem]/page:top-auto @max-[60rem]/page:right-auto @max-[60rem]/page:bottom-0 @max-[60rem]/page:left-[calc(50%-3.5px)] @max-[60rem]/page:rotate-135"
        />
      )}
      <p className="absolute top-[38px] right-0 left-0 m-0 font-medium text-foreground @max-[60rem]/page:top-1/2 @max-[60rem]/page:right-auto @max-[60rem]/page:left-[8.25rem] @max-[60rem]/page:-translate-y-1/2 @max-[60rem]/page:whitespace-nowrap">
        {over}
        {under !== undefined && (
          <span className="hidden font-normal text-muted-foreground @max-[60rem]/page:inline">
            {`, ${under}`}
          </span>
        )}
      </p>
      {under !== undefined && (
        <p
          className={cn(
            'absolute top-[74px] right-0 left-0 m-0 tabular-nums @max-[60rem]/page:hidden',
            late ? 'text-warning-ink' : 'text-muted-foreground',
          )}
        >
          {under}
        </p>
      )}
    </div>
  )
}
