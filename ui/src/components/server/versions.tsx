import { Link } from '@tanstack/react-router'
import { Boxes, Code, Package, Snowflake } from 'lucide-react'
import { useMemo, useState } from 'react'
import type { ImageUpdateStatus } from '../../host/update-status'
import { cn } from '../../lib/cn'
import { num } from '../../lib/format'
import { dayOf, timeOf } from '../../lib/home'
import { dateOf, findsPin, type Pin, pinsOf } from '../../lib/updates'
import type { UpdatesData } from '../../modules/system/data/updates'
import { Find, useCut } from '../cut'
import { Face, NoRows, Row, Rows } from '../home/rows'
import { IconTile } from '../icon-tile'
import { UpdateControl } from '../image-update'
import { PlacePage, SidePanel } from '../parts'
import { useNow } from '../poll'
import {
  CELL_NAME,
  CELL_QUIET,
  TABLE,
  TABLE_HEAD,
  TABLE_LINK,
  TABLE_ROW,
  TABLE_ROW_LINK,
} from '../table'
import { MONO } from '../tokens'
import { Button } from '../ui/button'
import { DaedalusUpdate, engineSays, short } from '../updates/daedalus'
import { NixosAbout, supportSays, useNixosRelease } from '../updates/nixos'
import { PinAbout } from '../updates/reader'
import { UpdatesLine } from '../updates/state'
import { Dot, Section } from '../viz'
import { MadeOf } from './made-of'
import { useHost, useRuns, useUpdates } from './reads'

// Everything with a version: Daedalus, the system under it, and each container and build base.

const GRID =
  'grid grid-cols-[minmax(0,1.2fr)_minmax(0,1.4fr)_minmax(0,0.8fr)_minmax(0,0.8fr)] gap-x-6 max-rail:grid-cols-[minmax(0,1fr)_auto] max-rail:gap-x-3'
const MANY = 24

export function Versions() {
  const { value: d, failed } = useUpdates()
  return (
    <PlacePage page="/computers/home/versions" state={<UpdatesLine d={d} />}>
      <MadeOf of="updates" />
      {d === null ? <NoRows failed={failed} n={10} /> : <All d={d} />}
    </PlacePage>
  )
}

function All({ d }: { d: UpdatesData }) {
  const [open, setOpen] = useState<string | null>(null)
  const pins = useMemo(() => pinsOf(d), [d])
  const close = () => setOpen(null)
  return (
    <div className="flex flex-col gap-11">
      <System d={d} open={open} setOpen={setOpen} />
      <Table pins={pins} status={d.status} open={open} setOpen={setOpen} />
      {open === 'daedalus' && (
        <SidePanel
          title="Daedalus"
          face={<IconTile src="/icon.svg" size={40} full />}
          state={engineSays[d.engine.verdict]}
          onClose={close}
        >
          <DaedalusUpdate e={d.engine} />
        </SidePanel>
      )}
    </div>
  )
}

function System({
  d,
  open,
  setOpen,
}: {
  d: UpdatesData
  open: string | null
  setOpen: (k: string | null) => void
}) {
  const now = useNow(false) ?? Date.now()
  const answer = useNixosRelease()
  const runs = useHost().value?.kernel ?? null
  const restart = useRuns().value?.runs.find(
    (r) => /reboot/.test(r.id) && r.nextAt !== null,
  )?.nextAt
  const support = supportSays(answer)
  const waits = runs !== null && runs !== d.nixos.kernel
  const toggle = (k: string) => () => setOpen(open === k ? null : k)
  return (
    <div className="grid grid-cols-2 gap-x-12 gap-y-11 @max-[52rem]/page:grid-cols-1">
      <Section title="Daedalus" place="computers/home/updates/all#Daedalus">
        <Rows label="Daedalus">
          <Row
            onClick={toggle('daedalus')}
            face={<IconTile src="/icon.svg" size={32} full />}
            name="What runs"
            what={
              d.engine.pinned?.lastModified == null ? (
                <span className={MONO}>{short(d.engine.pinned?.rev)}</span>
              ) : (
                <span title={short(d.engine.pinned.rev)}>
                  {dateOf(d.engine.pinned.lastModified)}
                </span>
              )
            }
            value={d.engine.verdict === 'current' ? 'The newest' : 'Newer ready'}
          />
          <Row
            onClick={toggle('daedalus')}
            face={<Face icon={Code} />}
            name="Built from"
            what={d.engine.clone === null ? 'No copy here' : 'The copy here'}
            value={d.engine.clone?.branch ?? ''}
          />
        </Rows>
      </Section>
      <Section title="NixOS" place="computers/home/updates/all#NixOS">
        <Rows label="NixOS">
          <Row
            tight
            onClick={toggle('nixos')}
            face={<Face icon={Snowflake} />}
            name="System"
            what={d.nixos.release}
            value={
              <>
                {support.late && <Dot state="warn" />}
                {support.says}
              </>
            }
          />
          <Row
            onClick={toggle('nixos')}
            face={<Face icon={Boxes} />}
            name="Linux"
            tight
            what={waits ? `${runs} to ${d.nixos.kernel}` : d.nixos.kernel}
            value={
              !waits
                ? 'Runs now'
                : restart == null
                  ? 'At the next restart'
                  : `${dayOf(restart, now)}, ${timeOf(restart)}`
            }
          />
        </Rows>
      </Section>
      {open === 'nixos' && (
        <SidePanel
          title="NixOS"
          face={<Face icon={Snowflake} size={40} />}
          state={`${d.nixos.release} ${d.nixos.codeName}`.trim()}
          onClose={() => setOpen(null)}
        >
          <NixosAbout facts={d.nixos} answer={answer} />
        </SidePanel>
      )}
    </div>
  )
}

const kindOf = (p: Pin): string => {
  const what =
    p.row.kind === 'container'
      ? null
      : p.row.image === null
        ? ''
        : `Built on ${p.row.image.split(/[:@]/)[0]?.split('/').at(-1) ?? 'a base'}`
  const image =
    p.row.image
      ?.split('@')[0]
      ?.replace(/:[^/]*$/, '')
      .replace(/^(docker|ghcr)\.io\/(library\/)?/, '') ?? ''
  if (what !== null) return [p.of, what].filter((x) => x !== null && x !== '').join('. ')
  return p.of ?? image
}

function Newest({ p }: { p: Pin }) {
  if (p.behind)
    return (
      <span className="inline-flex min-w-0 items-center gap-2 text-ui">
        <span className="truncate">{p.to === 'a new build' ? 'A new build' : p.to}</span>
        {p.held && <span className="flex-none text-muted-foreground">Held</span>}
      </span>
    )
  return (
    <span className={CELL_QUIET}>{p.row.verdict === 'unknown' ? 'Not known' : 'The same'}</span>
  )
}

function Table({
  pins,
  status,
  open,
  setOpen,
}: {
  pins: Pin[]
  status: ImageUpdateStatus
  open: string | null
  setOpen: (k: string | null) => void
}) {
  const [q, setQ] = useState('')
  const found = pins.filter((p) => findsPin(p, q))
  const { shown: list, more } = useCut(found, MANY, q !== '')
  const newer = pins.filter((p) => p.behind).length
  const i = list.findIndex((p) => p.key === open)
  const at = list[i]
  return (
    <Section
      title="Everything with a version"
      place="computers/home/updates/all#Everything with a version"
    >
      <div className="mb-3 flex flex-wrap items-center justify-between gap-3">
        <p className="m-0 text-body text-muted-foreground">
          {`${newer === 0 ? 'None' : num(newer)} of ${num(pins.length)} ${newer < 2 ? 'has' : 'have'} a newer one`}
        </p>
        <Find value={q} onChange={setQ} />
      </div>
      <ul className={TABLE} aria-label="Everything with a version">
        <li className={cn(TABLE_HEAD, GRID, 'max-rail:hidden')}>
          <span>Name</span>
          <span>Where it comes from</span>
          <span>You run</span>
          <span>Newest</span>
        </li>
        {list.map((p) => (
          <li
            key={p.key}
            data-on={p.key === open || undefined}
            className={cn(TABLE_ROW, TABLE_ROW_LINK, GRID, 'items-center data-on:before:bg-raised')}
          >
            <button
              type="button"
              onClick={() => setOpen(open === p.key ? null : p.key)}
              className={cn(
                TABLE_LINK,
                'flex min-w-0 cursor-pointer items-center gap-[11px] border-0 bg-transparent p-0 text-left',
              )}
            >
              {p.icon === null ? (
                <Face icon={p.row.kind === 'manual' ? Package : Boxes} size={26} />
              ) : (
                <IconTile src={p.icon} size={26} />
              )}
              <span className={CELL_NAME}>{p.name}</span>
            </button>
            <span className={cn(CELL_QUIET, 'truncate max-rail:hidden')}>{kindOf(p)}</span>
            <span className="truncate text-ui tabular-nums max-rail:order-3 max-rail:col-span-2 max-rail:pl-[37px] max-rail:text-muted-foreground">
              {p.from}
            </span>
            <Newest p={p} />
          </li>
        ))}
      </ul>
      {list.length === 0 && (
        <p className="m-0 py-8 text-body text-muted-foreground">Nothing here is called that.</p>
      )}
      {more}
      {at !== undefined && (
        <SidePanel
          title={at.name}
          face={
            at.icon === null ? (
              <Face icon={at.row.kind === 'manual' ? Package : Boxes} size={40} />
            ) : (
              <IconTile src={at.icon} size={40} />
            )
          }
          state={
            at.behind
              ? `${at.from} to ${at.to}`
              : `${at.from}, ${at.row.verdict === 'unknown' ? 'nothing to compare it with' : 'the newest'}`
          }
          onClose={() => setOpen(null)}
          onStep={(by) => {
            const to = list[i + by]
            if (to !== undefined) setOpen(to.key)
          }}
          {...(at.behind && !at.held
            ? {
                actions: (
                  <Button asChild>
                    <Link
                      to="/c/$category"
                      params={{ category: 'system' }}
                      search={{ tab: 'updates' }}
                    >
                      Go to its update
                    </Link>
                  </Button>
                ),
              }
            : {})}
        >
          <PinAbout key={at.key} p={at} />
          {!at.behind && <Again key={`again ${at.key}`} p={at} status={status} />}
        </SidePanel>
      )}
    </Section>
  )
}

/** What has nothing newer can still be fetched again, or go to another version. */
function Again({ p, status }: { p: Pin; status: ImageUpdateStatus }) {
  const r = p.row
  if (!r.updatable || r.tag === null) return null
  return (
    <Section title="Another version" place="computers/home/updates/all#Another version">
      <UpdateControl
        target={{
          container: r.container,
          tag: r.tag,
          target: r.target ?? r.tag,
          candidates: r.candidates,
          updatable: r.updatable,
          lockstep: r.lockstep,
          ceremony: r.ceremony,
          majorCeremony: r.majorCeremony,
        }}
        initialStatus={status}
      />
    </Section>
  )
}
