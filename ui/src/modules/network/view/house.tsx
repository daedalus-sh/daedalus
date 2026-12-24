import { Link } from '@tanstack/react-router'
import { Globe } from 'lucide-react'
import type { ReactNode } from 'react'
import { usePlaying } from '../../../components/home/reads'
import { Face } from '../../../components/home/rows'
import { IconTile } from '../../../components/icon-tile'
import { live } from '../../../components/live'
import { useAddress, type Who } from '../../../components/server/addresses'
import { Soon } from '../../../components/skeleton'
import { useModules } from '../../../components/tab-status'
import { cn } from '../../../lib/cn'
import { flagOf, num } from '../../../lib/format'
import { ownerTo } from '../../../lib/home'
import { fetchModuleBoards } from '../../../server/modules'
import type { OutboundData } from '../data/outbound'
import type { TraefikData } from '../data/proxy'
import type { InboundData } from '../data/wireguard'

// The home as a house: who can come in, through which door, and to what.

const tab = <T,>(name: string) =>
  live(
    async () =>
      (await fetchModuleBoards({ data: { module: 'network', tab: name } })).data as unknown as T,
    60_000,
  )
export const useProxy = tab<TraefikData>('proxy')
export const useVpn = tab<InboundData>('wireguard')
export const useExits = tab<OutboundData>('outbound')

const GRID =
  'grid grid-cols-[148px_212px_minmax(0,1fr)] @max-[60rem]/page:grid-cols-[116px_150px_minmax(0,1fr)] max-rail:grid-cols-[108px_minmax(0,1fr)]!'

type DoorState = 'open' | 'shut' | 'out' | 'broken'

function Door({
  who,
  flag,
  sub,
  through,
  rate,
  state = 'open',
  first,
  last,
  children,
}: {
  who: string
  flag?: string | null
  sub?: string | undefined
  through: string
  rate?: string | undefined
  state?: DoorState
  first?: boolean
  last?: boolean
  children: ReactNode
}) {
  const shut = state === 'shut'
  return (
    <li className={cn(GRID, 'relative min-h-[84px]')}>
      <div className="self-center pr-2 max-rail:pt-2.5 max-rail:pb-9">
        <b className="block font-bold text-[1.0625rem] leading-6 tracking-[-0.008em]">
          {who}
          {flag != null && ` ${flag}`}
        </b>
        <span className="block text-muted-foreground text-ui max-rail:hidden">{sub}</span>
      </div>
      <div className="relative self-center text-center text-note max-rail:absolute max-rail:top-[calc(50%+12px)] max-rail:left-0 max-rail:w-[108px] max-rail:text-left">
        <span className="block font-medium max-rail:font-normal max-rail:text-muted-foreground">
          {through}
        </span>
        <span
          aria-hidden="true"
          className={cn(
            'relative z-[2] my-[5px] block h-[1.5px]',
            shut
              ? 'bg-[repeating-linear-gradient(90deg,var(--faint)_0_5px,transparent_5px_10px)]'
              : '-mr-[26px] bg-(--chart-1) max-rail:-mr-4',
            state === 'broken' && 'bg-danger',
          )}
        >
          {!shut && (
            <span
              className={cn(
                'absolute -top-1 border-[4.75px] border-transparent',
                state === 'out'
                  ? '-left-px border-l-0 border-r-8 border-r-(--chart-1)'
                  : '-right-px border-r-0 border-l-8 border-l-(--chart-1)',
                state === 'broken' && 'border-l-danger',
              )}
            />
          )}
        </span>
        <span
          className={cn(
            'block min-h-[18px] text-muted-foreground tabular-nums max-rail:hidden',
            state === 'broken' && 'text-danger-ink',
          )}
        >
          {rate}
        </span>
      </div>
      <div
        className={cn(
          'relative flex flex-col justify-center gap-2.5 border-foreground border-x-2 py-3.5 pr-5.5 pl-10 max-rail:pr-2.5 max-rail:pl-6.5',
          first === true && 'rounded-t-[14px] border-t-2 pt-5',
          last === true && 'rounded-b-[14px] border-b-2 pb-5',
        )}
      >
        {!shut && (
          <span
            aria-hidden="true"
            className="absolute top-[calc(50%-17px)] -left-[3px] h-[34px] w-1 bg-background before:absolute before:-top-0.5 before:-left-[3px] before:h-0.5 before:w-2.5 before:rounded-[1px] before:bg-foreground after:absolute after:-bottom-0.5 after:-left-[3px] after:h-0.5 after:w-2.5 after:rounded-[1px] after:bg-foreground"
          />
        )}
        {children}
      </div>
    </li>
  )
}

const Says = ({ children }: { children: ReactNode }) => (
  <p className="m-0 text-body text-muted-foreground [&_b]:font-semibold [&_b]:text-foreground">
    {children}
  </p>
)

/** The marks of what is behind a door, each the way to its page. */
function Mark({ who, size }: { who: Who; size: number }) {
  if (who.owner?.id === 'daedalus') return <IconTile src="/icon.svg" full size={size} />
  return <Face owner={who.owner} icon={Globe} size={size} />
}

function Marks({ of, size = 36, max }: { of: Who[]; size?: number; max?: number }) {
  const modules = useModules()
  const once = of.filter(
    (w, i) => of.findIndex((o) => (o.owner?.id ?? o.name) === (w.owner?.id ?? w.name)) === i,
  )
  const shown = max === undefined ? once : once.slice(0, max)
  const rest = once.length - shown.length
  return (
    <div className="flex flex-wrap items-center gap-[7px]">
      {shown.map((w) => {
        const to = ownerTo(w.owner, modules)
        const face = <Mark key={w.name} who={w} size={size} />
        return to === null ? (
          <span key={w.name} title={w.name}>
            {face}
          </span>
        ) : (
          <Link
            key={w.name}
            {...to}
            activeProps={{}}
            title={w.owner?.name ?? w.name}
            aria-label={w.owner?.name ?? w.name}
            className="block rounded-[23%] hover:opacity-75"
          >
            {face}
          </Link>
        )
      })}
      {rest > 0 && (
        <Link
          to="/c/$category"
          params={{ category: 'network' }}
          search={{ tab: 'proxy' }}
          className="rounded-lg bg-raised px-2 text-foreground text-note leading-[26px] no-underline tabular-nums hover:bg-lifted hover:no-underline"
        >
          {`+${num(rest)}`}
        </Link>
      )}
    </div>
  )
}

const GAMES: Record<string, string> = { minecraft: 'Minecraft', factorio: 'Factorio' }

export function House() {
  const proxy = useProxy().value
  const vpn = useVpn().value
  const exits = useExits().value
  const playing = usePlaying().value
  const who = useAddress()
  const routes = (proxy?.routes ?? []).filter((r) => !r.disabled)
  const byUse = [...routes].sort((a, b) => (b.requests ?? 0) - (a.requests ?? 0))
  const web = byUse.filter((r) => r.remote)
  const home = byUse.filter((r) => !r.remote)
  const ports = (vpn?.ddns.needs ?? []).filter((n) => n.name in GAMES)
  const players = playing?.now.filter((s) => s.kind === 'players').length ?? 0
  const perHour = vpn?.tunnel.requestsPerHour ?? null
  const tunnelOk = vpn === null || vpn.tunnel.status === null || vpn.tunnel.status === 'healthy'
  const on = vpn?.wireguard.counts.connected ?? null
  const out = exits?.tunnels ?? []
  return (
    <div>
      <div className={cn(GRID, 'pb-2 text-muted-foreground text-note max-rail:hidden')}>
        <span>Outside</span>
        <span />
        <span className="pl-7">Home</span>
      </div>
      <ul
        className="m-0 list-none p-0"
        aria-label="Who can come in, through which door, and to what"
      >
        <Door
          first
          who="Anyone"
          sub="with the address"
          through="Cloudflare"
          state={tunnelOk ? 'open' : 'broken'}
          rate={
            !tunnelOk
              ? 'Not connected'
              : perHour === null
                ? undefined
                : `${num(Math.max(1, Math.round(perHour / 60)))} a minute`
          }
        >
          <Says>
            <b>{proxy === null ? <Soon w={92} /> : `${num(web.length)} addresses`}</b>
          </Says>
          <Marks of={web.map((r) => who(r.host))} />
        </Door>
        {ports.length > 0 && (
          <Door
            who="Players"
            sub="on your list"
            through={`${num(ports.length)} open ${ports.length === 1 ? 'port' : 'ports'}`}
            rate={players === 0 ? 'Nobody plays now' : 'Someone plays now'}
          >
            <Says>
              <b>{`${num(ports.length)} ${ports.length === 1 ? 'game' : 'games'}`}</b>
            </Says>
            <Marks of={ports.map((p) => who(p.name))} />
          </Door>
        )}
        <Door
          who="You, away"
          sub="and your guests"
          through="WireGuard"
          rate={on === null ? undefined : on === 0 ? 'Nobody now' : `${num(on)} connected`}
        >
          <Says>
            <b>Everything</b> as if at home
          </Says>
        </Door>
        <Door who="Everyone else" through="No door" state="shut" last={out.length === 0}>
          <Says>
            <b>{proxy === null ? <Soon w={92} /> : `${num(home.length)} only at home`}</b>
          </Says>
          <Marks of={home.map((r) => who(r.host))} size={26} max={18} />
        </Door>
        {out.map((t, i) => (
          <Door
            key={t.key}
            who={t.exit?.city ?? t.exit?.country ?? 'An exit'}
            flag={flagOf(t.exit?.country)}
            sub="a rented exit"
            through={t.provider ?? 'VPN'}
            state={t.up === false ? 'broken' : 'out'}
            rate={t.up === false ? 'Not connected' : 'Connected'}
            last={i === out.length - 1}
          >
            <Says>
              <b>{exitFor(t.tenants.map((x) => x.name))}</b>
              {t.up === false ? ' cannot leave now' : ' leaves from there'}
            </Says>
            <Marks
              of={t.tenants.filter((x) => !x.name.includes('exporter')).map((x) => who(x.name))}
              size={26}
            />
          </Door>
        ))}
      </ul>
    </div>
  )
}

/** What an exit is for: the one app on it, or the downloads. */
export function exitFor(tenants: string[]): string {
  const real = tenants.filter((n) => !n.includes('exporter'))
  if (real.length === 1) return (real[0] ?? '').replace(/^app-/, '')
  return 'Everything downloaded'
}
