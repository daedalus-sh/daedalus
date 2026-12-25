import { LogBoard } from '@daedalus/ui/components/logs'
import { Changelog } from '@daedalus/ui/components/release-notes'
import { compareOf, Open, ServiceHead, verdictOf } from '@daedalus/ui/components/service-head'
import { LIVE } from '@daedalus/ui/components/tokens'
import { Board, BoardGrid, Chip, Facts, Measures, Pulse } from '@daedalus/ui/components/viz'
import { cn } from '@daedalus/ui/lib/cn'
import { bytes, duration, num, rate } from '@daedalus/ui/lib/format'
import type { Downloaders } from '@daedalus/ui/modules/media/view/downloaders/shared'
import { TunnelBoard } from '@daedalus/ui/modules/media/view/downloaders/shared'
import {
  EMPTY,
  FOOT,
  NOTE,
  PROV,
  PROVS,
  QueueTable,
  TableSection,
} from '@daedalus/ui/modules/media/view/shared'
import type { Data } from './media.downloaders.data'

export function NzbPage({ d }: { d: Data & Pick<Downloaders, 'vpn'> }) {
  const { nzb } = d
  const inactive = nzb.servers.filter((s) => !s.active).length
  const total = nzb.freeBytes

  return (
    <>
      <ServiceHead
        logo="/icon-nzbget.svg"
        name="NZBGet"
        version={nzb.version}
        versionNote="reported by the app"
        verdict={verdictOf(nzb.gap)}
        compare={compareOf(nzb.gap, 'from /jsonrpc/version')}
        lede={
          <>
            The usenet half: faster than a torrent when the post is fully retained, useless when it
            is not. Retention belongs to the provider, so the news servers are listed here.
          </>
        }
        actions={<Open name="NZBGet" host="nzbget" />}
      />

      <BoardGrid>
        <Board
          title="Now"
          span={12}
          aside={
            <span className={LIVE}>
              <Pulse on={(nzb.rate ?? 0) > 0} tone="accent" />
              {nzb.paused ? 'Paused' : nzb.standby ? 'Nothing to do' : 'Downloading'}
            </span>
          }
        >
          <Measures
            items={[
              { k: 'Down', v: rate(nzb.rate) },
              { k: 'Left', v: bytes(nzb.remainingBytes) },
              { k: 'Today', v: bytes(nzb.dayBytes) },
              { k: 'This month', v: bytes(nzb.monthBytes) },
            ]}
          />
        </Board>

        <TableSection title="Downloads">
          <QueueTable
            label="NZBGet queue"
            detail="Left"
            empty="Nothing."
            rows={nzb.groups.map((g) => ({
              key: g.name,
              name: g.name,
              pct: g.pct,
              tone: 'muted',
              active: !nzb.paused,
              detail: `${bytes(g.remainingBytes)} left`,
            }))}
          />
        </TableSection>

        <Board
          title="News servers"
          span={6}
          aside={
            inactive === 0 ? (
              <span className={NOTE}>All answer</span>
            ) : (
              <span className={cn(NOTE, 'text-danger-ink')}>{num(inactive)} do not answer</span>
            )
          }
        >
          {nzb.servers.length === 0 ? (
            <p className={EMPTY}>The list could not be read.</p>
          ) : (
            <ul className={PROVS}>
              {nzb.servers.map((s) => (
                <li key={s.id} className={PROV}>
                  {/* Active is the norm and says so quietly; inactive is the
                      fault this panel exists for. */}
                  <span>News server {s.id}</span>
                  {s.active ? (
                    <span className="text-note text-muted-foreground">Answers</span>
                  ) : (
                    <Chip tone="bad">Does not answer</Chip>
                  )}
                </li>
              ))}
            </ul>
          )}
          <Facts
            list
            rows={[
              { k: 'Running for', v: duration(nzb.uptimeSeconds) },
              { k: 'Spent downloading', v: duration(nzb.downloadSeconds) },
              { k: 'Free', v: bytes(total) },
            ]}
          />
          <p className={FOOT}>
            A provider whose subscription lapses goes inactive and everything stops being found.
            From Sonarr&rsquo;s side that is indistinguishable from the release not existing.
          </p>
        </Board>

        <TunnelBoard vpn={d.vpn} span={6} />

        <Changelog gap={nzb.gap} span={8} aside={<span className={NOTE}>nzbgetcom/nzbget</span>} />

        <LogBoard source={{ container: 'nzbget' }} title="NZBGet logs" />
      </BoardGrid>
    </>
  )
}
