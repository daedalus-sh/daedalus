import { cn } from '../../lib/cn'
import { type DevicePart, type DeviceTab, deviceParts } from '../../lib/devices'
import { deviceTo } from '../shell/open'
import { Bar } from '../skeleton'
import { TabBar } from '../tabs'

// The pages of Devices before they are read: what is known already stands, the rest keeps its place.

const LINES = ['a', 'b', 'c', 'd', 'e', 'f'] as const

const Rows = ({ of, tall = false }: { of: number; tall?: boolean }) => (
  <div>
    {LINES.slice(0, of).map((line, i) => (
      <div
        key={line}
        className={cn(
          'flex items-center justify-between border-border border-b last:border-b-0',
          tall ? 'h-[71px]' : 'h-12',
        )}
      >
        <Bar w={`${String(6 + ((i * 3) % 4))}rem`} />
        <Bar w={`${String(4 + ((i * 2) % 3))}rem`} />
      </div>
    ))}
  </div>
)

export const Subjects = ({ of }: { of: number[] }) => (
  <div aria-busy="true">
    {of.map((n) => (
      <section
        key={n}
        className="grid gap-x-10 gap-y-3 border-border border-t py-6 first:border-t-0 first:pt-0 @min-[48rem]/page:grid-cols-[200px_minmax(0,1fr)]"
      >
        <span className="pt-1.5">
          <Bar w="7rem" h={14} />
        </span>
        <Rows of={n} />
      </section>
    ))}
  </div>
)

const Titled = ({ of, tall }: { of: number; tall?: boolean }) => (
  <div>
    <span className="mb-4 block pt-1.5">
      <Bar w="9rem" h={18} />
    </span>
    <Rows of={of} {...(tall === undefined ? {} : { tall })} />
  </div>
)

export const RolesWaiting = () => (
  <div aria-busy="true" className="flex flex-col gap-11">
    <Titled of={6} tall />
    <Titled of={4} />
  </div>
)

export const ManageWaiting = () => (
  <div aria-busy="true" className="flex flex-col gap-11">
    <Titled of={3} />
    <Titled of={2} />
    <Subjects of={[5, 4]} />
  </div>
)

/** The parts of Machine. It stands from the first moment, whatever is still on its way. */
export const Parts = ({ id, os, part }: { id: string | null; os: string; part: DevicePart }) =>
  deviceParts(os).length > 0 && (
    <TabBar
      tabs={deviceParts(os)}
      active={part}
      linkTo={(p) => ({ ...deviceTo(id, 'machine', p), replace: true })}
    />
  )

export function Waiting({
  id,
  os,
  tab,
  part,
}: {
  id: string
  os: string
  tab: DeviceTab
  part: DevicePart
}) {
  return (
    <>
      {tab === 'machine' && <Parts id={id} os={os} part={part} />}
      {tab === 'overview' ? (
        <div aria-busy="true" className="grid gap-x-14 gap-y-11 @min-[48rem]/page:grid-cols-2">
          <Titled of={4} />
          <Titled of={5} />
        </div>
      ) : tab === 'settings' ? (
        <div aria-busy="true" className="flex max-w-[46rem] flex-col gap-11">
          <Titled of={2} />
          <Titled of={4} />
        </div>
      ) : (
        <Subjects of={[4, 5]} />
      )}
    </>
  )
}
