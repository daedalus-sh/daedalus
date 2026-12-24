import { useNavigate } from '@tanstack/react-router'
import { Globe } from 'lucide-react'
import { type ReactNode, useState } from 'react'
import { cn } from '../../lib/cn'
import { num } from '../../lib/format'
import { type ModuleSwitch, webPublicAfter } from '../../lib/module-switch'
import type { NetworkDraft, NetworkEffective } from '../../lib/operation-types'
import { setModuleWebFn } from '../../server/modules'
import { Segmented } from '../controls'
import { Find, useCut } from '../cut'
import { GuardedAwait } from '../error'
import { Face } from '../home/rows'
import { PageState } from '../parts'
import { useAddress } from '../server/addresses'
import { BoardsSkeleton } from '../skeleton'
import {
  CELL_NAME,
  CELL_QUIET,
  CELL_SUB,
  TABLE,
  TABLE_EMPTY,
  TABLE_HEAD,
  TABLE_ROW,
} from '../table'
import { Button } from '../ui/button'
import { useAction } from '../use-action'
import { Dot, Section } from '../viz'
import { Outbound, sourceOf } from './network-outbound'

// Server › Network › Addresses: the server's own, who can reach each service, and what goes out
// where (./network-outbound.tsx). A change of reach is the module's own web switch: it waits for
// Apply.

/** The module and web entry that publish a web app, for the reach switch. */
function webOf(switches: ModuleSwitch[], name: string) {
  for (const m of switches) {
    const w = m.web.find((x) => x.name === name)
    if (w !== undefined) return { id: m.id, w }
  }
  return null
}

const REACH: Record<string, string> = { public: 'Anyone', home: 'At home' }
const SIGN_IN: Record<string, string> = { own: 'Its own', box: 'Pocket ID', none: 'None' }

const GRID = cn(
  'grid items-center gap-x-6 grid-cols-[minmax(0,1fr)_8rem_7rem_9rem]',
  '@max-[40rem]/table:grid-cols-[minmax(0,1fr)_auto] @max-[40rem]/table:gap-x-3',
)
const WIDE = '@max-[40rem]/table:hidden'

function ReachRow({
  name,
  route,
  switches,
}: {
  name: string
  route: NetworkEffective['inbound'][string]
  switches: ModuleSwitch[]
}) {
  const { run, busy, error } = useAction()
  const who = useAddress()(route.hostname)
  const owner = webOf(switches, name)
  const after = owner === null ? null : webPublicAfter(owner.w) ? 'public' : 'home'
  const moved = after !== null && after !== route.reach
  const next = (after ?? route.reach) === 'public' ? 'home' : 'public'
  const can = owner !== null && (next === 'home' || route.allows.allowPublic)
  const reach = REACH[route.reach] ?? route.reach
  const signIn = SIGN_IN[route.signIn] ?? route.signIn
  const chosen = route.reachSource !== 'module' || route.signInSource !== 'module'
  return (
    <li className={cn(GRID, TABLE_ROW)}>
      <span className="flex min-w-0 items-center gap-3">
        <Face size={24} owner={who.owner} icon={Globe} />
        <span className="min-w-0">
          <span className={cn(CELL_NAME, 'block')}>{who.owner?.name ?? name}</span>
          <span className={cn(CELL_SUB, 'block')}>{route.hostname}</span>
          <span className={cn(CELL_SUB, 'hidden @max-[40rem]/table:block')}>
            {`${reach}. Sign-in: ${signIn}`}
          </span>
        </span>
      </span>
      <span className={WIDE}>
        {reach}
        {moved && (
          <span className="block text-note text-warning-ink">
            {`${REACH[after ?? ''] ?? ''} after Apply`}
          </span>
        )}
        {!moved && chosen && (
          <span className="block text-muted-foreground text-note">
            {`Set in ${sourceOf(route.reachSource !== 'module' ? route.reachSource : route.signInSource)}`}
          </span>
        )}
      </span>
      <span className={cn(CELL_QUIET, WIDE)}>{signIn}</span>
      <span className="flex justify-end">
        {can && owner !== null ? (
          <Button
            size="sm"
            variant="outline"
            disabled={busy}
            onClick={() =>
              run(() => setModuleWebFn({ data: { id: owner.id, name, public: next === 'public' } }))
            }
          >
            {busy ? 'Changing…' : next === 'public' ? 'Open to anyone' : 'Keep at home'}
          </Button>
        ) : (
          <span className={cn(CELL_QUIET, WIDE)}>
            {who.owner?.kind === 'app' && who.owner.id !== 'daedalus'
              ? 'Set in the app'
              : 'Stays home'}
          </span>
        )}
      </span>
      {moved && (
        <span className="col-span-full hidden pl-9 text-note text-warning-ink @max-[40rem]/table:block">
          {`${REACH[after ?? ''] ?? ''} after Apply`}
        </span>
      )}
      {error !== null && (
        <span role="alert" className="col-span-full text-danger-ink text-ui">
          {error}
        </span>
      )}
    </li>
  )
}

export function Inbound({ net, switches }: { net: NetworkEffective; switches: ModuleSwitch[] }) {
  const [show, setShow] = useState<'all' | 'public' | 'home'>('all')
  const [q, setQ] = useState('')
  const all = Object.entries(net.inbound).sort((a, b) => a[0].localeCompare(b[0]))
  const open = all.filter(([, r]) => r.reach === 'public').length
  const s = q.trim().toLowerCase()
  const list = all.filter(
    ([n, r]) =>
      (show === 'all' || r.reach === show) &&
      (s === '' || `${n} ${r.hostname}`.toLowerCase().includes(s)),
  )
  const { shown, more } = useCut(list, 14, s !== '' || show === 'public')
  return (
    <>
      <PageState>
        <span className="inline-flex items-center gap-2">
          <Dot state="ok" />
          {`${num(open)} of ${num(all.length)} open to anyone`}
        </span>
      </PageState>
      <Section
        title="Who can reach what"
        aside={<Find value={q} onChange={setQ} label="Find an address" />}
      >
        <div>
          <Segmented
            className="mb-3.5 self-start"
            label="Which addresses"
            value={show}
            onChange={setShow}
            options={[
              { value: 'all', label: 'All', count: all.length },
              { value: 'public', label: 'Anyone', count: open },
              { value: 'home', label: 'At home', count: all.length - open },
            ]}
          />
          <ul className={TABLE}>
            <li aria-hidden="true" className={cn(GRID, TABLE_HEAD)}>
              <span>Service</span>
              <span className={WIDE}>Who can reach it</span>
              <span className={WIDE}>Sign-in</span>
              <span />
            </li>
            {shown.length === 0 && <li className={TABLE_EMPTY}>None with that name</li>}
            {shown.map(([n, r]) => (
              <ReachRow key={n} name={n} route={r} switches={switches} />
            ))}
          </ul>
          {more}
          <p className="explain">
            At home means inside the house and over the VPN. Anyone adds the way in from the
            internet. A change waits for Apply and restarts nothing. Only a service that allows it
            can be opened, and one with no sign-in of its own keeps the one of Pocket ID.
          </p>
        </div>
      </Section>
    </>
  )
}

type Which = 'own' | 'inbound' | 'outbound'

/** The page: its three parts, once the controller says what is in force. */
export function NetworkSections({
  section,
  net,
  switches,
  draft,
  addresses,
}: {
  section: 'inbound' | 'outbound' | undefined
  net: NetworkEffective | null
  switches: Promise<ModuleSwitch[]> | null
  draft: Promise<NetworkDraft> | null
  addresses: ReactNode
}) {
  const go = useNavigate()
  if (net === null) return <>{addresses}</>
  return (
    <div className="flex flex-col gap-8">
      <Segmented<Which>
        className="self-start"
        label="Part of this page"
        value={section ?? 'own'}
        onChange={(v) =>
          void go({
            to: '/settings',
            search: v === 'own' ? { tab: 'network' } : { tab: 'network', section: v },
          })
        }
        options={[
          { value: 'own', label: 'Its own' },
          { value: 'inbound', label: 'Who gets in' },
          { value: 'outbound', label: 'What goes out' },
        ]}
      />
      {section === undefined && addresses}
      {section === 'inbound' && switches !== null && (
        <GuardedAwait
          resetKey="inbound"
          slot="modules"
          promise={switches}
          fallback={<BoardsSkeleton spans={[12]} />}
        >
          {(rows) => <Inbound net={net} switches={rows} />}
        </GuardedAwait>
      )}
      {section === 'outbound' && draft !== null && (
        <GuardedAwait
          resetKey="outbound"
          slot="network-draft"
          promise={draft}
          fallback={<BoardsSkeleton spans={[12]} />}
        >
          {(d) => <Outbound net={net} draft={d} />}
        </GuardedAwait>
      )}
    </div>
  )
}
