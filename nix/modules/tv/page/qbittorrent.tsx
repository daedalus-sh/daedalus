import { LogBoard } from '@daedalus/ui/components/logs'
import { Changelog } from '@daedalus/ui/components/release-notes'
import { compareOf, Open, ServiceHead, verdictOf } from '@daedalus/ui/components/service-head'
import { LIVE } from '@daedalus/ui/components/tokens'
import { Board, BoardGrid, Facts, Measures, Pulse } from '@daedalus/ui/components/viz'
import { bytes, num, rate, until } from '@daedalus/ui/lib/format'
import type { Downloaders } from '@daedalus/ui/modules/media/view/downloaders/shared'
import { TunnelBoard } from '@daedalus/ui/modules/media/view/downloaders/shared'
import { FOOT, NOTE, QueueTable, TableSection } from '@daedalus/ui/modules/media/view/shared'
import type { Data } from './media.downloaders.data'

export function QbtPage({ d }: { d: Data & Pick<Downloaders, 'vpn'> }) {
  const { qbt } = d

  return (
    <>
      <ServiceHead
        logo="/icon-qbittorrent.svg"
        name="qBittorrent"
        version={qbt.version}
        versionNote="reported by the app"
        verdict={verdictOf(qbt.gap)}
        compare={compareOf(qbt.gap, 'from /api/v2/app/version')}
        lede={
          <>
            The torrent half, and what the *arrs reach for first. It runs in gluetun&rsquo;s
            namespace: without a forwarded port it downloads and never seeds.
          </>
        }
        actions={<Open name="qBittorrent" host="qbittorrent" />}
      />

      <BoardGrid>
        <Board
          title="Now"
          span={12}
          aside={
            <span className={LIVE}>
              <Pulse on={(qbt.down ?? 0) + (qbt.up ?? 0) > 0} tone="accent" />
              {qbt.connection === null
                ? 'Not known'
                : qbt.connection.charAt(0).toUpperCase() + qbt.connection.slice(1)}
            </span>
          }
        >
          <Measures
            items={[
              { k: 'Down', v: rate(qbt.down) },
              { k: 'Up', v: rate(qbt.up) },
              { k: 'Down since it started', v: bytes(qbt.sessionDown) },
              { k: 'Up since it started', v: bytes(qbt.sessionUp) },
              { k: 'Free', v: bytes(qbt.freeBytes) },
            ]}
          />
        </Board>

        <TableSection title="Downloads">
          <QueueTable
            label="Torrents"
            detail="Speed, size, time left"
            empty={
              qbt.reachable
                ? 'Nothing. What finished is in the library.'
                : 'qBittorrent did not accept the login.'
            }
            rows={qbt.transfers.map((t) => ({
              key: t.name,
              name: t.name,
              pct: t.pct,
              tone: 'muted',
              active: t.active,
              detail: (
                <>
                  {t.active && <>{rate(t.down)}, </>}
                  {bytes(t.size)}
                  {t.etaSeconds !== null && <>, {until(t.etaSeconds)} left</>}
                  {t.pct >= 100 && <>, gave back {t.ratio.toFixed(2)} times</>}
                </>
              ),
            }))}
          />
        </TableSection>

        <Board title="By state" span={6}>
          <Facts
            list
            rows={[
              { k: 'Downloading', v: num(qbt.counts.leeching) },
              { k: 'Giving back', v: num(qbt.counts.seeding) },
              {
                k: 'Nobody has it',
                v:
                  qbt.counts.stalled === 0 ? (
                    num(0)
                  ) : (
                    <span className="text-warning-ink">{num(qbt.counts.stalled)}</span>
                  ),
              },
              {
                k: 'Failed',
                v:
                  qbt.counts.errored === 0 ? (
                    num(0)
                  ) : (
                    <span className="text-danger-ink">{num(qbt.counts.errored)}</span>
                  ),
              },
            ]}
          />
          <p className={FOOT}>
            Nobody has it is the state that needs reading in context: with a forwarded port it
            usually means no seeders, and without one it means every torrent will end up here.
          </p>
        </Board>

        <TunnelBoard vpn={d.vpn} span={6} />

        <Changelog gap={qbt.gap} span={8} aside={<span className={NOTE}>qbittorrent</span>} />

        <LogBoard source={{ container: 'qbittorrent' }} title="qBittorrent logs" />
      </BoardGrid>
    </>
  )
}
