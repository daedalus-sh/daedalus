import { Link } from '@tanstack/react-router'
import type { ReactNode } from 'react'
import { type ModuleSwitch, webPublicAfter } from '../../lib/module-switch'
import type { NetworkEffective } from '../../server/connectivity'
import { setModuleWebFn } from '../../server/modules'
import { GuardedAwait } from '../error'
import { BoardsSkeleton } from '../skeleton'
import { CELL_QUIET } from '../table'
import { Button } from '../ui/button'
import { useAction } from '../use-action'
import { Chip } from '../viz'
import { Mono, NOTE, SECTIONS, Section } from './shared'

// Settings › Network, Inbound and Outbound (wave 6.6.5): the effective
// record beside the source that won it (spec 3). Reach is changed here
// through the module's own web switch, into the draft, landed by Apply.
// Exits, their tenants and forward proxies are shown with what a move would
// restart; choosing them is written to network.json, which the draft does
// not hold yet, so this screen says so instead of offering a button that
// could not land.

const ROW =
  'flex flex-wrap items-center gap-x-3 gap-y-1 border-hairline border-b px-5 py-3 last:border-b-0'

const SOURCE: Record<string, string> = {
  module: 'its default',
  site: 'site.json',
  network: 'network.json',
  run: 'this run',
  app: 'its app',
}
const sourceOf = (s: string) => SOURCE[s] ?? s

/** The module and web entry that publish a web app, for the reach switch. */
function webOf(switches: ModuleSwitch[], name: string) {
  for (const m of switches) {
    const w = m.web.find((x) => x.name === name)
    if (w !== undefined) return { id: m.id, w }
  }
  return null
}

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
  const owner = webOf(switches, name)
  const after = owner === null ? null : webPublicAfter(owner.w) ? 'public' : 'home'
  const moved = after !== null && after !== route.reach
  const next = (after ?? route.reach) === 'public' ? 'home' : 'public'
  const can = owner !== null && (next === 'home' || route.allows.allowPublic)
  return (
    <li className={ROW}>
      <Mono className="text-foreground">{route.hostname}</Mono>
      <Chip tone={route.reach === 'public' ? 'warn' : 'muted'}>{route.reach}</Chip>
      <Chip tone="muted">sign-in: {route.signIn}</Chip>
      <span className={CELL_QUIET}>from {sourceOf(route.reachSource)}</span>
      {moved && <Chip tone="warn">{after} after Apply</Chip>}
      {can && owner !== null && (
        <Button
          size="sm"
          variant="outline"
          className="ml-auto"
          disabled={busy}
          onClick={() =>
            run(() =>
              setModuleWebFn({
                data: { id: owner.id, name, public: next === 'public' },
              }),
            )
          }
        >
          {next === 'public' ? 'Make public' : 'Home only'}
        </Button>
      )}
      {error !== null && <span className="basis-full text-[0.8rem] text-danger">{error}</span>}
    </li>
  )
}

export function Inbound({ net, switches }: { net: NetworkEffective; switches: ModuleSwitch[] }) {
  const names = Object.keys(net.inbound).sort()
  return (
    <div className={SECTIONS}>
      <Section
        title="Inbound"
        description="Who can reach each service the site may set, and how they sign in."
        aside={<>{String(names.length)} services</>}
        body={
          <ul className="m-0 list-none p-0">
            {names.map((n) => {
              const r = net.inbound[n]
              return r === undefined ? null : (
                <ReachRow key={n} name={n} route={r} switches={switches} />
              )
            })}
          </ul>
        }
      >
        <p className={NOTE}>
          Home answers inside the house and over the VPN; public adds the tunnel. A route change
          reloads the proxy and DNS and restarts nothing. Only services whose module allows public
          access can be made public, and one with no login of its own keeps the box's sign-in.
        </p>
      </Section>
    </div>
  )
}

export function Outbound({ net }: { net: NetworkEffective }) {
  const exits = Object.keys(net.exits).sort()
  const runs = Object.keys(net.runs).sort()
  const proxies = Object.keys(net.proxies).sort()
  return (
    <div className={SECTIONS}>
      <Section
        title="Exits"
        description="The VPNs containers leave through, and who rides each."
        body={
          <ul className="m-0 list-none p-0">
            {exits.length === 0 && <li className={ROW}>No exit on this box.</li>}
            {exits.map((id) => {
              const e = net.exits[id]
              if (e === undefined) return null
              return (
                <li key={id} className={ROW}>
                  <Mono className="text-foreground">{id}</Mono>
                  {e.keyExpiry !== null && <Chip tone="muted">key until {e.keyExpiry}</Chip>}
                  <span className={CELL_QUIET}>
                    {e.tenants.length === 0 ? 'no tenant' : e.tenants.join(', ')}
                  </span>
                </li>
              )
            })}
          </ul>
        }
      >
        <p className={NOTE}>
          Each exit is one VPN config in the vault. Moving the owner restarts every tenant.
        </p>
      </Section>
      <Section
        title="What leaves through them"
        description="Each container on an exit, the exits it may move to, and what a move restarts."
        body={
          <ul className="m-0 list-none p-0">
            {runs.map((id) => {
              const r = net.runs[id]
              if (r === undefined) return null
              const others = r.eligible.filter((x) => x !== r.exit)
              return (
                <li key={id} className={ROW}>
                  <Mono className="text-foreground">{id}</Mono>
                  <Chip tone="muted">{r.exit}</Chip>
                  <span className={CELL_QUIET}>from {sourceOf(r.source)}</span>
                  <span className={CELL_QUIET}>
                    {others.length === 0
                      ? 'pinned'
                      : others
                          .map((x) => {
                            const also = r.restartByExit[x] ?? []
                            return also.length === 0 ? x : `${x} (restarts ${also.join(', ')})`
                          })
                          .join('; ')}
                  </span>
                </li>
              )
            })}
          </ul>
        }
      />
      <Section
        title="Forward proxies"
        description="The approved forward proxy each direct client may use."
        body={
          <ul className="m-0 list-none p-0">
            {proxies.length === 0 && <li className={ROW}>No client on this box may use one.</li>}
            {proxies.map((id) => {
              const p = net.proxies[id]
              if (p === undefined) return null
              return (
                <li key={id} className={ROW}>
                  <Mono className="text-foreground">{id}</Mono>
                  <Chip tone={p.selected === null ? 'muted' : 'info'}>
                    {p.selected ?? 'direct'}
                  </Chip>
                  <span className={CELL_QUIET}>approved: {p.allowed.join(', ')}</span>
                </li>
              )
            })}
          </ul>
        }
      >
        <p className={NOTE}>
          Moving a container to another exit, choosing a forward proxy and loading a new exit are
          written to network.json, which the draft does not hold yet: they are shown here, and
          changed in the site files until it does.
        </p>
      </Section>
    </div>
  )
}

const SECTION_LINKS = [
  { id: undefined, label: 'Addresses' },
  { id: 'inbound', label: 'Inbound' },
  { id: 'outbound', label: 'Outbound' },
] as const

/**
 * The Network tab: its addresses, and, once the controller answers the
 * effective record, Inbound and Outbound beside them (`?section=`).
 */
export function NetworkSections({
  section,
  net,
  switches,
  addresses,
}: {
  section: 'inbound' | 'outbound' | undefined
  net: NetworkEffective | null
  switches: Promise<ModuleSwitch[]> | null
  addresses: ReactNode
}) {
  if (net === null) return <>{addresses}</>
  return (
    <div className="flex flex-col gap-5">
      <nav aria-label="Network sections" className="flex gap-4 text-[0.85rem]">
        {SECTION_LINKS.map((s) => (
          <Link
            key={s.label}
            to="/settings"
            search={s.id === undefined ? { tab: 'network' } : { tab: 'network', section: s.id }}
            className={section === s.id ? 'text-foreground underline' : 'text-muted-foreground'}
          >
            {s.label}
          </Link>
        ))}
      </nav>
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
      {section === 'outbound' && <Outbound net={net} />}
    </div>
  )
}
