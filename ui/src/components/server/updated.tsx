import { Link } from '@tanstack/react-router'
import { ArrowDownToLine, ArrowRight } from 'lucide-react'
import { useState } from 'react'
import type { About, Happened } from '../../host/controller/generated'
import { called } from '../../lib/called'
import { cn } from '../../lib/cn'
import { duration } from '../../lib/format'
import { askedBy, dayOf, ownerTo, timeOf } from '../../lib/home'
import { plain } from '../../lib/updates'
import { fetchActivity } from '../../server/runs'
import { Find } from '../cut'
import { Face, NoRows } from '../home/rows'
import { PlacePage, SidePanel } from '../parts'
import { useNow } from '../poll'
import { useModules } from '../tab-status'
import {
  CELL_NAME,
  CELL_QUIET,
  CELL_SUB,
  TABLE,
  TABLE_HEAD,
  TABLE_LINK,
  TABLE_ROW,
  TABLE_ROW_LINK,
} from '../table'
import { MONO } from '../tokens'
import { Button } from '../ui/button'
import { UpdatesLine } from '../updates/state'
import { useAction } from '../use-action'
import { Dot, Facts } from '../viz'
import { ownerOf } from './addresses'
import { MadeOf } from './made-of'
import { useManyEvents, useUpdates } from './reads'

// Every update that was made: what, from which version to which, how long it took and how it ended.

const GRID =
  'grid grid-cols-[minmax(0,1.4fr)_minmax(0,1.6fr)_90px_130px] gap-x-6 max-rail:grid-cols-[minmax(0,1fr)_auto] max-rail:gap-x-3'

type Line = { key: string; e: Happened; a: About | null }
const linesOf = (events: readonly Happened[]): Line[] =>
  events
    .filter((e) => e.kind === 'update')
    .flatMap((e) =>
      (e.about.length === 0 ? [null] : e.about).map((a, i) => ({
        key: `${String(e.at)} ${a?.name ?? ''} ${String(i)}`,
        e,
        a,
      })),
    )

const version = (v: string | null | undefined) =>
  v == null
    ? null
    : plain(/^[0-9a-z]{30,}$|^[0-9a-f]{12,}$/.test(v) ? v.slice(0, 7) : (v.split('@')[0] ?? v))
/** One module can hold several services: then which of them it was. */
const nameOf = (l: Line) => (l.a === null ? 'The system' : called(l.a.name))
const faceOf = (l: Line) => (l.a === null ? null : ownerOf(l.a.name, l.a.owner))

function Went({ e }: { e: Happened }) {
  if (e.went === 'done') return <span>Done</span>
  if (e.went === 'going')
    return (
      <span className="inline-flex items-center gap-2">
        <Dot state="run" />
        Going on
      </span>
    )
  return (
    <span className="inline-flex items-center gap-2">
      <Dot state={e.went === 'failed' ? 'bad' : 'warn'} />
      {e.went === 'failed' ? 'Rolled back' : e.went === 'stopped' ? 'Stopped' : 'Not known'}
    </span>
  )
}
function Change({ a }: { a: About | null }) {
  const [from, to] = [version(a?.from), version(a?.to)]
  if (to === null) return <span className="text-muted-foreground max-rail:hidden">Not said</span>
  return (
    <span className="inline-flex min-w-0 flex-wrap items-center gap-x-1.5 tabular-nums [overflow-wrap:anywhere]">
      {from !== null && from !== to && (
        <>
          {from}
          <ArrowRight aria-label="to" className="size-3.5 flex-none text-muted-foreground" />
        </>
      )}
      {from === to ? `${to}, a new build` : to}
    </span>
  )
}

export function Updated() {
  const { value, failed } = useManyEvents()
  const d = useUpdates().value
  const now = useNow(false) ?? Date.now()
  const [older, setOlder] = useState<{ events: Happened[]; next: number | null } | null>(null)
  const { run, busy, error } = useAction()
  const [q, setQ] = useState('')
  const [open, setOpen] = useState<string | null>(null)
  const next = older === null ? (value?.next ?? null) : older.next
  const all = linesOf([...(value?.events ?? []), ...(older?.events ?? [])])
  const list = all.filter((l) =>
    `${nameOf(l)} ${l.a?.name ?? ''} ${l.a?.to ?? ''}`
      .toLowerCase()
      .includes(q.trim().toLowerCase()),
  )
  const i = list.findIndex((l) => l.key === open)
  const at = list[i]
  const when = (s: number) => `${dayOf(s, now)}, ${timeOf(s)}`
  return (
    <PlacePage page="/computers/home/updated" state={<UpdatesLine d={d} />}>
      <MadeOf of="updates" />
      <div className="mb-4 flex justify-end">
        <Find value={q} onChange={setQ} />
      </div>
      {value === null ? (
        <NoRows failed={failed} n={8} />
      ) : (
        <>
          <ul className={TABLE} aria-label="Updates that were made">
            <li className={cn(TABLE_HEAD, GRID, 'max-rail:hidden')}>
              <span>What</span>
              <span>Change</span>
              <span className="text-right">Took</span>
              <span>Result</span>
            </li>
            {list.map((l) => (
              <li
                key={l.key}
                data-on={l.key === open || undefined}
                className={cn(
                  TABLE_ROW,
                  TABLE_ROW_LINK,
                  GRID,
                  'items-center data-on:before:bg-raised',
                )}
              >
                <button
                  type="button"
                  onClick={() => setOpen(open === l.key ? null : l.key)}
                  className={cn(
                    TABLE_LINK,
                    'flex min-w-0 cursor-pointer items-center gap-[11px] border-0 bg-transparent p-0 text-left',
                  )}
                >
                  <Face owner={faceOf(l)} icon={ArrowDownToLine} size={26} />
                  <span className="min-w-0">
                    <span className={cn(CELL_NAME, 'block leading-[17px]')}>{nameOf(l)}</span>
                    <span className={cn(CELL_SUB, 'block leading-[17px]')}>{when(l.e.at)}</span>
                  </span>
                </button>
                <span className="min-w-0 max-rail:order-3 max-rail:col-span-2 max-rail:pl-[37px] max-rail:text-muted-foreground">
                  <Change a={l.a} />
                </span>
                <span className={cn(CELL_QUIET, 'text-right max-rail:hidden')}>
                  {l.e.endedAt === null ? '' : duration(l.e.endedAt - l.e.at)}
                </span>
                <Went e={l.e} />
              </li>
            ))}
          </ul>
          {list.length === 0 && (
            <p className="m-0 py-8 text-body text-muted-foreground">
              {q === '' ? 'Nothing was updated yet.' : 'Nothing here is called that.'}
            </p>
          )}
          {next !== null && (
            <Button
              type="button"
              variant="outline"
              className="mt-5"
              disabled={busy}
              onClick={() =>
                run(
                  async () => {
                    // Most of what happened is no update: on until one turns up.
                    let events: Happened[] = []
                    let from: number | null = next
                    while (from !== null && linesOf(events).length === 0) {
                      const more = await fetchActivity({ data: { limit: 200, before: from } })
                      events = [...events, ...more.events]
                      from = more.next
                    }
                    setOlder((o) => ({ events: [...(o?.events ?? []), ...events], next: from }))
                  },
                  { invalidate: false },
                )
              }
            >
              {busy ? 'Reading' : 'Show earlier'}
            </Button>
          )}
          {older !== null && next === null && (
            <p className="m-0 mt-5 text-muted-foreground text-ui">Nothing earlier is kept.</p>
          )}
          {error !== null && (
            <p role="alert" className="m-0 mt-3 text-danger-ink text-ui">
              {error}
            </p>
          )}
        </>
      )}
      {at !== undefined && (
        <UpdatedPanel
          l={at}
          when={when}
          onClose={() => setOpen(null)}
          onStep={(by) => {
            const to = list[i + by]
            if (to !== undefined) setOpen(to.key)
          }}
        />
      )}
    </PlacePage>
  )
}

function UpdatedPanel({
  l,
  when,
  onClose,
  onStep,
}: {
  l: Line
  when: (s: number) => string
  onClose: () => void
  onStep: (by: 1 | -1) => void
}) {
  const to = ownerTo(l.a?.owner ?? null, useModules())
  const { e, a } = l
  const others = e.about.filter((x) => x !== a).map((x) => called(x.name))
  const facts: [string, string | null][] = [
    ['From', version(a?.from)],
    ['To', version(a?.to)],
    ['Began', when(e.at)],
    ['Took', e.endedAt === null ? null : duration(e.endedAt - e.at)],
    ['Asked by', e.who === null ? 'Nobody, it went by itself' : askedBy(e.who)],
    ['Moved together with', others.length === 0 ? null : others.join(', ')],
  ]
  return (
    <SidePanel
      title={nameOf(l)}
      face={<Face owner={faceOf(l)} icon={ArrowDownToLine} size={40} />}
      state={<Went e={e} />}
      onClose={onClose}
      onStep={onStep}
      {...(to === null
        ? {}
        : {
            actions: (
              <Button asChild variant="outline">
                <Link {...to}>{`Open ${nameOf(l)}`}</Link>
              </Button>
            ),
          })}
    >
      {e.says !== '' && <p className="m-0 text-body">{e.says}</p>}
      {e.why !== null && <p className="m-0 text-body text-danger-ink">{e.why}</p>}
      <Facts
        list
        rows={[
          ...facts.flatMap(([k, v]) => (v === null ? [] : [{ k, v }])),
          ...(a === null
            ? []
            : [{ k: 'Its name in the system', v: <span className={MONO}>{a.name}</span> }]),
          ...(e.id === null || !/^[0-9a-f]{7,}$/.test(e.id)
            ? []
            : [{ k: 'Written as', v: <span className={MONO}>{e.id.slice(0, 8)}</span> }]),
        ]}
      />
    </SidePanel>
  )
}
