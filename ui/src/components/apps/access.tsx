import { Link } from '@tanstack/react-router'
import { useState } from 'react'
import { ACCESS_WINDOWS, type AccessWindow, WINDOW_SPEC } from '../../lib/access-window'
import { cn } from '../../lib/cn'
import { num } from '../../lib/format'
import type { AppTabData } from '../../lib/operation-types'
import { useSite } from '../../lib/site-context'
import { EMPTY, FOOT, SEGMENT_ITEM, SEGMENT_ITEM_ON, SEGMENT_TRACK } from '../tokens'
import { Alert, AlertDescription } from '../ui/alert'
import { Board, BoardGrid, Stat, StatStrip } from '../viz'
import {
  AgentsBoard,
  ClientsBoard,
  CountriesBoard,
  PathsBoard,
  RejectsBoard,
} from './access-boards'
import { ACCESS_NOTE, GeoPanel } from './access-map'
import { LEDE } from './shared'

export type AccessData = Extract<AppTabData, { kind: 'access' }>['access']

/**
 * Who is reaching this app from the internet.
 *
 * Only the Cloudflare tunnel can answer that. The edge forwards
 * Cf-Connecting-Ip and Cf-Ipcountry, traefik's access log keeps both (beside
 * User-Agent and X-Forwarded-For), and Loki has that log — so an app published through the tunnel has a
 * real client identity per request. A LAN request has none: rootlessport
 * rewrites the source address on the way in, and every device in the house
 * arrives as the same bridge IP.
 *
 * So this is not "no data yet" for an internal app, it is "there is no such
 * thing", and the empty state says which.
 */
export function Access({
  name,
  hostname,
  stage,
  access,
  range,
}: {
  name: string
  hostname: string
  stage: string
  access: AccessData
  range: AccessWindow
}) {
  const { grafanaUrl } = useSite()
  // The country pointed at, on the map or in the list.
  const [country, setCountry] = useState<string | null>(null)
  if (stage !== 'live') {
    return (
      <BoardGrid>
        <Board title="Visitors" span={12}>
          <p className={EMPTY}>
            {name} is {stage === 'off' ? 'not exposed' : 'only reachable at home'}, so there are no
            visitors to show.
          </p>
          <p className={FOOT}>
            Only visits from the internet can be told apart: at home, every phone and computer
            reaches your home the same way. To count visitors, open {name} to the internet in its
            settings.
          </p>
        </Board>
      </BoardGrid>
    )
  }

  const spec = WINDOW_SPEC[range]
  const okRate = access.total > 0 ? ((access.total - access.rejected) / access.total) * 100 : null
  const picker = (
    // Deliberately links, not buttons — the window is in the URL, so a chosen
    // range survives a refresh and can be sent to someone.
    <nav className={SEGMENT_TRACK}>
      {ACCESS_WINDOWS.map((w) => (
        <Link
          key={w}
          to="/apps/$name"
          params={{ name }}
          search={(prev) => ({ ...prev, tab: 'access' as const, range: w })}
          className={cn(SEGMENT_ITEM, 'px-2.5 py-0.5 text-note', w === range && SEGMENT_ITEM_ON)}
          // "true", not "page": the active window is the current selection,
          // not the current location — the page is the same either side.
          aria-current={w === range ? 'true' : undefined}
          replace
        >
          {WINDOW_SPEC[w].label}
        </Link>
      ))}
    </nav>
  )

  if (!access.available) {
    return (
      <BoardGrid>
        <Board title="Visitors" span={12} aside={picker}>
          <p className={EMPTY}>The log did not answer.</p>
        </Board>
      </BoardGrid>
    )
  }

  return (
    <div className="flex flex-col gap-6">
      <div className="flex flex-wrap items-baseline justify-between gap-2.5">
        {/* No cap on the measure: the sentence names a hostname and a window
            and belongs on one line whenever the page is wide enough for it. */}
        <p className={cn(LEDE, 'm-0 max-w-none flex-[1_1_20rem]')}>
          Requests from the internet to <code>{hostname}</code> in {spec.prose}.
        </p>
        {picker}
      </div>

      {access.truncated && (
        <Alert className="mb-5">
          <AlertDescription>
            More requests than one query can return. The totals below are exact; the breakdowns
            describe the most recent {num(access.sampled)}.
          </AlertDescription>
        </Alert>
      )}

      <StatStrip>
        <Stat label="Requests" value={access.total.toLocaleString('en-US')} spark={access.series} />
        <Stat
          label="Visitors"
          value={access.clients.toLocaleString('en-US')}
          sub="Different addresses"
        />
        <Stat label="Countries" value={access.countries.toLocaleString('en-US')} />
        <Stat
          label="Refused"
          value={access.rejected.toLocaleString('en-US')}
          tone={okRate !== null && okRate < 50 ? 'warn' : undefined}
          sub={okRate === null ? 'Nothing yet' : `${okRate.toFixed(0)}% were answered`}
        />
      </StatStrip>

      {access.total === 0 ? (
        <BoardGrid>
          <Board title="Where from" span={12}>
            <p className={EMPTY}>
              Nothing arrived through the tunnel in {spec.prose}. The route exists; nothing outside
              is visiting it.
            </p>
            <p className={FOOT}>{ACCESS_NOTE}</p>
          </Board>
        </BoardGrid>
      ) : (
        <BoardGrid>
          <GeoPanel
            access={access}
            hostname={hostname}
            range={range}
            lit={country}
            onPoint={setCountry}
          />
          <CountriesBoard access={access} lit={country} onPoint={setCountry} />
          <ClientsBoard access={access} />
          <PathsBoard access={access} />

          <AgentsBoard access={access} />

          <RejectsBoard access={access} grafanaUrl={grafanaUrl} range={range} />
        </BoardGrid>
      )}
    </div>
  )
}
