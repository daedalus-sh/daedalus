import { Link } from '@tanstack/react-router'
import { LayoutGridIcon, ListIcon, PlusIcon, SearchIcon } from 'lucide-react'
import { type ReactNode, useMemo, useState } from 'react'
import {
  type Entry,
  entriesOf,
  type GroupId,
  groupsOf,
  type Says,
  stateOf,
} from '../../lib/app-groups'
import type { AppListData, AppListRow } from '../../lib/apps/replies'
import { client } from '../../lib/client'
import { cn } from '../../lib/cn'
import type { ExternalApp } from '../../lib/external-apps'
import type { ModuleSwitch } from '../../lib/module-switch'
import { AppIcon } from '../controls'
import { useEdges } from '../edges'
import { usePlaying, useVerdict, useWaiting } from '../home/reads'
import { Row, Rows } from '../home/rows'
import { PageHead } from '../page'
import { appTo, serviceTo } from '../shell/open'
import { useModules } from '../tab-status'
import { Button } from '../ui/button'
import { Find } from '../ui/find'
import { Picker } from '../ui/picker'
import { Section } from '../viz'
import { Count } from '../viz/stats'
import { OwnList, SiteNotes } from './own-list'
import { MiniTile, PictureTile, ServiceFace, State } from './tiles'

type View = 'grid' | 'list'
const KEEP = 'daedalus:apps'

function useView(): [View, (v: View) => void] {
  const [view, set] = useState<View>(() => {
    try {
      return localStorage.getItem(KEEP) === 'list' ? 'list' : 'grid'
    } catch {
      return 'grid'
    }
  })
  return [
    view,
    (v) => {
      set(v)
      try {
        localStorage.setItem(KEEP, v)
      } catch {
        // It is only not remembered.
      }
    },
  ]
}

/** Everything people open: your own apps, and the services by what they are for. */
export function AppsHead({ tools }: { tools?: ReactNode }) {
  return (
    <PageHead
      title="Apps"
      place
      aside={
        <>
          {tools !== undefined && (
            <span className="mr-1 flex items-center gap-1.5 @max-[52rem]/page:hidden">{tools}</span>
          )}
          <Button asChild variant="outline">
            <Link to="/catalog">
              <PlusIcon /> Add
            </Link>
          </Button>
        </>
      }
    />
  )
}

type Only = 'all' | 'wrong' | 'setup' | 'waits' | 'live' | 'lab' | 'off'
const ONLY: readonly (readonly [Only, string])[] = [
  ['all', 'All'],
  ['wrong', 'Need a look'],
  ['setup', 'Setting up'],
  ['waits', 'Change waits'],
  ['live', 'Open to anyone'],
  ['lab', 'At home only'],
  ['off', 'Closed'],
]

/** Changed here, and not applied yet. */
const waits = (a: AppListRow) => !a.managedInNix && !a.isNew && a.drift.length > 0

export function AppsPage({
  group,
  list,
  switches,
}: {
  group: GroupId | null
  list: AppListData
  switches: ModuleSwitch[]
}) {
  const modules = useModules()
  const verdict = useVerdict().value
  const waiting = useWaiting().value
  const playing = usePlaying().value
  const [q, setQ] = useState('')
  const [show, setShow] = useState<Only>('all')
  const [view, setView] = useView()
  const newer = useMemo(
    () => waiting?.things.flatMap((t) => (t.kind === 'updates' ? t.names : [])) ?? [],
    [waiting],
  )
  const services = useMemo(
    () => entriesOf(modules, switches, verdict, newer),
    [modules, switches, verdict, newer],
  )
  const asked = q.trim().toLowerCase()
  const met = (...words: (string | null | undefined)[]) =>
    asked === '' || words.join(' ').toLowerCase().includes(asked)

  const said = (a: AppListRow): Says | null => {
    if (a.isNew) return { dot: 'run', says: 'Setting up' }
    const is =
      stateOf(verdict?.services.find((v) => v.owner.kind === 'app' && v.owner.id === a.name)) ??
      (a.stage === 'off' ? { dot: null, says: 'Closed' } : null)
    if (!waits(a)) return is
    return is === null
      ? { dot: null, says: 'Change waits' }
      : { ...is, says: `${is.says}, change waits` }
  }
  const wrong = (dot: Says['dot'] | undefined) => dot === 'bad' || dot === 'warn'
  const ownIs: Record<Only, (a: AppListRow) => boolean> = {
    all: () => true,
    wrong: (a) => wrong(said(a)?.dot),
    setup: (a) => a.isNew,
    waits,
    live: (a) => a.stage === 'live',
    lab: (a) => a.stage === 'lab',
    off: (a) => a.stage === 'off',
  }
  // A site kept elsewhere is open to anyone.
  const siteIs = (e: ExternalApp, o: Only) =>
    o === 'all' || o === 'live' || (o === 'wrong' && wrong(siteSays(e).dot))
  const only: { value: Only; label: string }[] = ONLY.flatMap(([value, label]) => {
    const n =
      list.apps.filter(ownIs[value]).length + list.external.filter((e) => siteIs(e, value)).length
    return n === 0 && value !== show
      ? []
      : [{ value, label: value === 'all' ? label : `${label}, ${String(n)}` }]
  })
  const own = list.apps.filter((a) => met(a.name, a.description, a.hostname) && ownIs[show](a))
  const sites = list.external.filter(
    (e) => met(e.name, e.host, e.description, e.repo) && siteIs(e, show),
  )
  const found = services.filter((e) => met(e.name, e.line, e.words, e.id))
  const groups = groupsOf(modules).filter((g) => group === null || g.id === group)
  /** What a service says when nothing is wrong: what plays in it now, or what it is. */
  const line = (e: Entry) => {
    const now = playing?.now.find((s) => s.owner?.kind === 'module' && s.owner.id === e.module)
    return now !== undefined && (e.runs === undefined || e.id === 'jellyfin') ? now.name : e.line
  }

  const parts = groups.flatMap((g): ReactNode[] => {
    if (g.id === 'yours') {
      const n = own.length + sites.length
      // Off the page, its platforms' notes are about nothing the search asked for.
      const notes = asked === '' && show === 'all' ? list.offboxStatus : []
      if (n === 0 && asked !== '') return []
      return [
        <Section
          key={g.id}
          title={
            <>
              {g.label}
              <Count n={n} />
            </>
          }
          place="apps/yours#Apps"
          aside={
            <Picker
              aria-label="Which of yours"
              className="-mr-2 h-8 w-auto border-0 bg-transparent px-2 text-muted-foreground max-rail:h-10"
              value={show}
              onChange={(v) => setShow(v as Only)}
              options={only}
            />
          }
        >
          {view === 'list' ? (
            <OwnList apps={own} sites={sites} said={said} />
          ) : (
            <ul className="m-0 grid list-none grid-cols-4 gap-x-5 gap-y-3.5 p-0 @max-[56rem]/page:grid-cols-3 @max-[40rem]/page:grid-cols-2 @max-[40rem]/page:gap-x-3">
              {own.map((a) => (
                <PictureTile
                  key={a.name}
                  to={appTo(a.name)}
                  name={a.name}
                  picture={
                    a.shot === null ? null : client.picture(`deploy-shot/${a.name}?v=${a.shot}`)
                  }
                  face={(size) => <AppIcon name={a.name} hasIcon={a.hasIcon} size={size} />}
                  says={said(a)}
                  href={a.stage === 'off' || a.isNew ? null : `https://${a.hostname}`}
                />
              ))}
              {sites.map((e) => (
                <PictureTile
                  key={e.id}
                  to={{ to: '/apps/offbox/$id', params: { id: e.id } }}
                  name={e.name}
                  picture={null}
                  face={(size) => <AppIcon name={e.id} hasIcon={e.hasIcon} size={size} />}
                  says={siteSays(e)}
                  href={`https://${e.host}`}
                />
              ))}
            </ul>
          )}
          <SiteNotes notes={notes} />
        </Section>,
      ]
    }
    const mine = found.filter((e) => e.group === g.id)
    if (mine.length === 0) return []
    return [
      <Section
        key={g.id}
        title={
          <>
            {g.label}
            <Count n={mine.length} />
          </>
        }
        place={`apps/${g.id}#Apps`}
      >
        {view === 'list' ? (
          <Rows label={g.label}>
            {mine.map((e) => (
              <Row
                key={e.id}
                to={serviceTo(e.id)}
                face={<ServiceFace s={e} size={32} />}
                name={e.name}
                what={line(e)}
                value={e.state === null ? null : <State says={e.state} />}
              />
            ))}
          </Rows>
        ) : (
          <ul className="m-0 grid list-none grid-cols-4 gap-2.5 p-0 @max-[64rem]/page:grid-cols-3 @max-[40rem]/page:grid-cols-2 @max-[30rem]/page:grid-cols-1 @max-[40rem]/page:gap-2">
            {mine.map((e) => (
              <MiniTile
                key={e.id}
                to={serviceTo(e.id)}
                s={e}
                line={line(e)}
                says={e.state}
                href={e.href}
              />
            ))}
          </ul>
        )}
      </Section>,
    ]
  })

  const tools = (
    <>
      <Find label="Find an app" value={q} onChange={setQ} />
      <Button
        type="button"
        variant="ghost"
        size="icon-sm"
        className="size-8 max-rail:size-10 aria-pressed:bg-raised aria-pressed:text-foreground"
        aria-label="Pictures"
        title="Pictures"
        aria-pressed={view === 'grid'}
        onClick={() => setView('grid')}
      >
        <LayoutGridIcon />
      </Button>
      <Button
        type="button"
        variant="ghost"
        size="icon-sm"
        className="size-8 max-rail:size-10 aria-pressed:bg-raised aria-pressed:text-foreground"
        aria-label="List"
        title="List"
        aria-pressed={view === 'list'}
        onClick={() => setView('list')}
      >
        <ListIcon />
      </Button>
    </>
  )
  return (
    <>
      <AppsHead tools={tools} />
      <div data-place="apps#Search" className="-mt-5 mb-9 flex min-w-0 flex-col gap-3">
        <Chips group={group} />
        <span className="hidden items-center gap-1.5 @max-[52rem]/page:flex">{tools}</span>
      </div>
      {parts.length > 0 ? (
        <div className="flex flex-col gap-11">{parts}</div>
      ) : (
        <div className="grid justify-items-center gap-1 py-20 text-center">
          <SearchIcon className="mb-3 size-6 text-muted-foreground" aria-hidden="true" />
          <h2 className="m-0 text-section">No app called “{q.trim()}”</h2>
          <p className="m-0 mb-4 text-muted-foreground">It may be something you can add.</p>
          <Button asChild variant="outline">
            <Link to="/catalog">Look in what you can add</Link>
          </Button>
        </div>
      )}
    </>
  )
}

const capital = (s: string): string => s.charAt(0).toUpperCase() + s.slice(1)

const siteSays = (e: ExternalApp): Says =>
  e.state === 'failed'
    ? { dot: 'bad', says: 'Not published' }
    : e.state === 'building'
      ? { dot: 'run', says: 'Building' }
      : e.warnings.length > 0
        ? { dot: 'warn', says: capital(e.warnings[0] ?? '') }
        : { dot: null, says: 'Site' }

const CHIP =
  'inline-flex h-8 flex-none items-center rounded-full bg-raised px-3.5 font-semibold text-foreground text-ui no-underline transition-colors duration-[120ms] hover:bg-lifted hover:no-underline active:bg-press max-rail:h-10'

/** All, or one group: an address each. On a phone they scroll. */
export function Chips({ group }: { group: GroupId | null }) {
  const modules = useModules()
  const all = [{ id: null, label: 'All' }, ...groupsOf(modules)]
  const { ref, onScroll, fade } = useEdges(group ?? 'apps')
  return (
    <nav
      ref={ref}
      onScroll={onScroll}
      aria-label="Which apps"
      className={cn(
        'relative -mx-1 flex min-w-0 gap-1.5 overflow-x-auto px-1 py-0.5 [scrollbar-width:none] max-rail:-mx-5 max-rail:px-5 [&::-webkit-scrollbar]:hidden',
        fade,
      )}
    >
      {all.map((g) => (
        <Link
          key={g.label}
          to="/apps"
          // The chosen one pressed again is All again.
          search={g.id === null || g.id === group ? {} : { tab: g.id }}
          replace
          activeProps={{}}
          data-tab={g.id ?? 'apps'}
          aria-current={g.id === group ? 'page' : undefined}
          className={cn(
            CHIP,
            g.id === group && 'bg-primary text-primary-foreground hover:bg-primary',
          )}
        >
          {g.label}
        </Link>
      ))}
    </nav>
  )
}
