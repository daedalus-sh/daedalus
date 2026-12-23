import { Link } from '@tanstack/react-router'
import type { ReactNode } from 'react'
import { type ModuleSwitch, webPublicAfter } from '../../lib/module-switch'
import type { NetworkDraft, NetworkEffective } from '../../lib/operation-types'
import { setModuleWebFn } from '../../server/modules'
import { GuardedAwait } from '../error'
import { BoardsSkeleton } from '../skeleton'
import { CELL_QUIET } from '../table'
import { Button } from '../ui/button'
import { useAction } from '../use-action'
import { Chip } from '../viz'
import { Outbound, ROW, sourceOf } from './network-outbound'
import { Mono, NOTE, SECTIONS, Section } from './shared'

// Server › Network › Addresses, Inbound and Outbound (wave 6.6.5): the effective
// record beside the source that won it (spec 3). Reach is changed here
// through the module's own web switch, into the draft, landed by Apply.
// Outbound, its exits and forward proxies, is ./network-outbound.tsx.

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
      {error !== null && <span className="basis-full text-ui text-danger-ink">{error}</span>}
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
  draft,
  addresses,
}: {
  section: 'inbound' | 'outbound' | undefined
  net: NetworkEffective | null
  switches: Promise<ModuleSwitch[]> | null
  draft: Promise<NetworkDraft> | null
  addresses: ReactNode
}) {
  if (net === null) return <>{addresses}</>
  return (
    <div className="flex flex-col gap-5">
      <nav aria-label="Network sections" className="flex gap-4 text-ui">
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
