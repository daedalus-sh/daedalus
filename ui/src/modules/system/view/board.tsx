import { useCut } from '../../../components/cut'
import { OutIcon } from '../../../components/out-icon'
import { PageState } from '../../../components/parts'
import { useNow } from '../../../components/poll'
import { CELL_NAME, CELL_QUIET, TABLE, TABLE_HEAD, TABLE_ROW } from '../../../components/table'
import { Dot, Facts, Section } from '../../../components/viz'
import { cn } from '../../../lib/cn'
import { bytes, DASH, num, shortVendor } from '../../../lib/format'
import { dated, dayOf, timeOf } from '../../../lib/home'
import type { SystemData } from '../data'

// Server › System › Motherboard: its firmware, and every newer one with what it changes.

type Board = Extract<SystemData, { tab: 'board' }>

export function BoardView({ d }: { d: Board }) {
  const r = d.releases
  const newest = r.releases[0]
  const now = useNow(false) ?? Date.now()
  const checked = r.checkedAt === null ? null : Date.parse(r.checkedAt) / 1000
  return (
    <>
      <PageState>
        <span className="inline-flex items-center gap-2">
          <Dot state={r.behind === 0 ? 'ok' : 'off'} />
          {r.behind === null
            ? `Firmware ${r.running ?? DASH}`
            : r.behind === 0
              ? `Firmware ${r.running ?? DASH}, the newest`
              : `Firmware ${r.running ?? DASH}, ${num(r.behind)} newer`}
        </span>
      </PageState>
      <div className="flex flex-col gap-11">
        <Section title="Firmware">
          <Facts
            list
            rows={[
              { k: 'Installed', v: `${d.bios.version ?? DASH}, from ${dated(d.bios.date)}` },
              {
                k: 'Newest',
                v: newest === undefined ? DASH : `${newest.version}, from ${dated(newest.date)}`,
              },
              { k: 'Made by', v: shortVendor(d.bios.vendor) },
              {
                k: 'Last looked',
                v: checked === null ? 'Never' : `${dayOf(checked, now)}, ${timeOf(checked)}`,
              },
            ]}
          />
          <p className="explain">
            Newer firmware is installed at the home computer itself, from the menu that opens when
            it starts. Daedalus never does it. On a computer that works well, only do it for
            something you need from the list below.
          </p>
        </Section>
        <Releases r={r} />
        <Section title="Motherboard">
          <Facts
            list
            rows={[
              { k: 'Model', v: d.model ?? DASH },
              { k: 'Made by', v: shortVendor(d.vendor) },
              { k: 'Revision', v: d.revision ?? DASH },
              ...(d.form === null ? [] : [{ k: 'Form', v: d.form }]),
            ]}
          />
        </Section>
      </div>
    </>
  )
}

const GRID = cn(
  'grid grid-cols-[70px_110px_minmax(0,1fr)_90px] items-start gap-x-6',
  'max-rail:grid-cols-[60px_minmax(0,1fr)] max-rail:gap-x-3',
)

function Releases({ r }: { r: Board['releases'] }) {
  const { shown, more } = useCut(r.releases, Math.max(r.behind ?? 0, 5))
  if (r.releases.length === 0)
    return (
      <Section title="Every firmware">
        <p className="m-0 text-muted-foreground text-ui">
          {r.error ?? 'The maker has no list that can be read.'}
        </p>
      </Section>
    )
  return (
    <Section
      title="Every firmware"
      {...(r.behind === null ? { note: 'The installed one is not on the maker’s list.' } : {})}
    >
      <ul className={TABLE}>
        <li aria-hidden="true" className={cn(GRID, TABLE_HEAD)}>
          <span>Version</span>
          <span className="max-rail:hidden">From</span>
          <span>What changes</span>
          <span className="text-right max-rail:hidden">File</span>
        </li>
        {shown.map((x) => (
          <li key={x.version} className={cn(GRID, TABLE_ROW, 'py-3')}>
            <span className={CELL_NAME}>{x.version}</span>
            <span className={cn(CELL_QUIET, 'max-rail:hidden')}>{dated(x.date)}</span>
            <span className="flex min-w-0 flex-col gap-0.5 text-ui">
              {x.version === r.running && (
                <span className="inline-flex items-center gap-2 font-semibold">
                  <Dot state="ok" />
                  Installed
                </span>
              )}
              <span className="hidden text-muted-foreground max-rail:inline">{dated(x.date)}</span>
              {x.notes.length === 0 ? (
                <span className="text-muted-foreground">The maker wrote nothing</span>
              ) : (
                x.notes.map((n) => <span key={n}>{n}</span>)
              )}
            </span>
            <span className={cn(CELL_QUIET, 'text-right max-rail:hidden')}>
              {x.url === null ? (
                bytes(x.sizeBytes)
              ) : (
                <a
                  href={x.url}
                  target="_blank"
                  rel="noreferrer"
                  className="text-muted-foreground no-underline hover:text-foreground"
                >
                  {bytes(x.sizeBytes)} <OutIcon />
                </a>
              )}
            </span>
          </li>
        ))}
      </ul>
      {more}
    </Section>
  )
}
