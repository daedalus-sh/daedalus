import { type PointerEvent, useEffect, useState } from 'react'
import type { AccessWindow } from '../../lib/access-window'
import { cn } from '../../lib/cn'
import { countryName } from '../../lib/country-name'
import { flagOf, num } from '../../lib/format'
import { useSite } from '../../lib/site-context'
import { Ago } from '../ago'
import { OutIcon } from '../out-icon'
import { FOOT } from '../tokens'
import { Button } from '../ui/button'
import { Board } from '../viz'
import type { AccessData } from './access'

/**
 * Where this host's remote requests came from, drawn here.
 *
 * Shaded from `access.geo`, the same Cf-Ipcountry counts the Countries board
 * lists, over Natural Earth outlines baked into world-map.json
 * (scripts/world-map.mjs). It used to be the App access dashboard's Grafana
 * geomap in an iframe, which came back as Pocket ID's refusal to be framed
 * whenever the browser held no Grafana session, i.e. most of the time.
 *
 * The outlines are a lazy chunk (~120 kB), so the frame holds its size until
 * they arrive. Shade is log-scaled: one country usually dominates, and a linear
 * scale would leave every other country at the floor.
 */
export function GeoPanel({
  access,
  lit,
  onPoint,
  hostname,
  range,
}: {
  access: AccessData
  lit: string | null
  onPoint: (code: string | null) => void
  hostname: string
  range: AccessWindow
}) {
  const { grafanaUrl } = useSite()
  // Where the pointer is on the map, for the card beside it.
  const [at, setAt] = useState<{ x: number; y: number; w: number } | null>(null)
  const [map, setMap] = useState<WorldMap | null>(null)
  useEffect(() => {
    let live = true
    void import('./world-map.json').then((m) => {
      if (live) setMap(m.default as WorldMap)
    })
    return () => {
      live = false
    }
  }, [])

  const from = new Map(access.geo.map((g) => [g.code, g]))
  const max = Math.max(1, ...access.geo.map((g) => g.count))
  const shade = (n: number) => 0.25 + 0.75 * (Math.log(n + 1) / Math.log(max + 1))
  const over = lit === null ? undefined : from.get(lit)
  const on = (code: string) => ({
    onPointerMove: (e: PointerEvent<SVGElement>) => {
      const box = e.currentTarget.ownerSVGElement?.getBoundingClientRect()
      if (box === undefined) return
      setAt({ x: e.clientX - box.x, y: e.clientY - box.y, w: box.width })
      onPoint(code)
    },
  })
  const leave = () => {
    setAt(null)
    onPoint(null)
  }
  const step = (code: string) =>
    cn(
      'transition-opacity duration-[120ms] motion-reduce:transition-none',
      over !== undefined && lit !== code && from.has(code) && 'opacity-35',
    )

  return (
    <Board
      title="Where from"
      span={12}
      aside={
        <Button asChild variant="outline" size="sm">
          <a
            href={`${grafanaUrl}/d/s2-app-access/app-access?var-host=${encodeURIComponent(hostname)}&from=now-${range}&to=now`}
            target="_blank"
            rel="noreferrer"
            className="hover:no-underline"
          >
            Grafana <OutIcon />
          </a>
        </Button>
      }
    >
      <div className="relative aspect-[1000/489] w-full" onPointerLeave={leave}>
        {map !== null && (
          <svg
            viewBox={map.viewBox}
            className="block h-full w-full select-none"
            onPointerMove={(e) => e.target === e.currentTarget && leave()}
            role="img"
            aria-label={`Remote requests to ${hostname} by country`}
          >
            {Object.entries(map.countries).map(([code, c]) => {
              const n = from.get(code)?.count
              return (
                <path
                  key={code}
                  d={c.d}
                  {...on(code)}
                  className={cn(
                    step(code),
                    'stroke-background [stroke-width:0.5]',
                    n === undefined ? 'fill-raised' : 'fill-primary',
                  )}
                  fillOpacity={n === undefined ? undefined : lit === code ? 1 : shade(n)}
                />
              )
            })}
            {Object.entries(map.dots).map(([code, c]) => {
              const n = from.get(code)?.count
              if (n === undefined) return null
              return (
                <circle
                  key={code}
                  cx={c.x}
                  cy={c.y}
                  r={3.5}
                  {...on(code)}
                  className={cn('fill-primary stroke-background [stroke-width:1]', step(code))}
                  fillOpacity={lit === code ? 1 : shade(n)}
                />
              )
            })}
          </svg>
        )}
        {at !== null && lit !== null && (
          <Country at={at} code={lit} from={over} total={access.total} />
        )}
      </div>
      <p className={FOOT}>{ACCESS_NOTE}</p>
    </Board>
  )
}

/** What came from one country, beside the pointer. */
function Country({
  at,
  code,
  from,
  total,
}: {
  at: { x: number; y: number; w: number }
  code: string
  from: AccessData['geo'][number] | undefined
  total: number
}) {
  const right = at.x > at.w / 2
  const low = at.y > 150
  return (
    <div
      className="pointer-events-none absolute z-10 w-60 rounded-xl border border-border bg-popover px-3.5 py-3 text-ui shadow-lg"
      style={{
        ...(right ? { right: at.w - at.x + 14 } : { left: at.x + 14 }),
        ...(low ? { bottom: `calc(100% - ${String(at.y - 10)}px)` } : { top: at.y + 14 }),
      }}
    >
      <p className="m-0 flex items-center gap-2 font-semibold text-body">
        <span aria-hidden="true">{flagOf(code)}</span>
        <span className="min-w-0 truncate">{countryName(code)}</span>
      </p>
      {from === undefined ? (
        <p className="m-0 mt-0.5 text-muted-foreground">Nobody from here</p>
      ) : (
        <>
          <p className="m-0 mt-0.5 text-muted-foreground tabular-nums">
            {`${num(from.count)} ${from.count === 1 ? 'request' : 'requests'}, ${share(from.count, total)}`}
          </p>
          <dl className="m-0 mt-2.5 grid grid-cols-[auto_minmax(0,1fr)] gap-x-4 gap-y-1 [&_dd]:m-0 [&_dd]:truncate [&_dd]:text-right [&_dd]:tabular-nums [&_dt]:text-muted-foreground">
            <dt>Visitors</dt>
            <dd>{num(from.clients)}</dd>
            <dt>Refused</dt>
            <dd>{from.rejected === 0 ? 'None' : num(from.rejected)}</dd>
            <dt>Mostly</dt>
            <dd className="font-mono text-note leading-[inherit]">{from.path}</dd>
            <dt>Last one</dt>
            <dd>
              <Ago at={from.ms} />
            </dd>
          </dl>
        </>
      )}
    </div>
  )
}

const share = (n: number, of: number): string => {
  const p = of === 0 ? 0 : (n / of) * 100
  return p < 1 ? 'under 1%' : `${p.toFixed(0)}%`
}

type WorldMap = {
  viewBox: string
  countries: Record<string, { name: string; d: string }>
  dots: Record<string, { name: string; x: number; y: number }>
}

/** What this tab counts and where its map comes from. Folds behind the map's ⓘ, and the
    empty board's when there is nothing to map. */
export const ACCESS_NOTE =
  'Only tunnel traffic is counted. Loki keeps 30 days, so that is the longest window there is. The map counts the same Cf-Ipcountry header as the Countries board, and its Grafana link opens the App access dashboard filtered to this host; the link on the rejected-requests board opens the fleet-wide Security dashboard instead.'
