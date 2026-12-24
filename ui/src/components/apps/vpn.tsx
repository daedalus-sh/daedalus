import { DASH, flag } from '../../lib/format'
import type { AppTabData } from '../../lib/operation-types'
import { FOOT } from '../tokens'
import { Board, BoardGrid, Facts, Stat, StatStrip } from '../viz'
import { type AppRecord, LEDE } from './shared'

/**
 * The VPN this app's traffic exits through.
 *
 * An egress app has no network stack of its own: it borrows a gluetun
 * container's namespace. Private links can serve the app directly. Everything below
 * therefore describes that gluetun instance, scraped under a prometheus job
 * named after the container.
 */
export function Vpn({
  app,
  data,
}: {
  app: AppRecord
  data: Extract<AppTabData, { kind: 'vpn' }>['vpn']
}) {
  if (app.egressContainer === null) {
    return (
      <p className={LEDE}>
        This app’s traffic leaves the house directly. Egress is set in Nix rather than here: it
        pairs a gluetun container with a host port, and both move together.
      </p>
    )
  }

  return (
    <>
      <StatStrip>
        <Stat
          label="Tunnel"
          value={data.up === null ? 'Not known' : data.up ? 'Connected' : 'Down'}
          tone={data.up === null ? 'warn' : data.up ? 'ok' : 'bad'}
          sub={
            data.uptime24h === null
              ? 'No history yet'
              : `${data.uptime24h.toFixed(2)}% of the last day`
          }
        />
        <Stat label="Exit" value={flag(data.country)} sub={data.city ?? 'Place not known'} />
        <Stat label="Address" value={data.ip ?? DASH} sub="What the internet sees" />
        <Stat
          label="Forwarded port"
          value={data.forwardedPort === null ? 'None' : String(data.forwardedPort)}
          // Only a port-forwarding instance (ProtonVPN's) gets one; gluetun
          // publishes no series at all otherwise.
          sub={data.forwardedPort === null ? 'Not asked for' : 'The internet reaches the app here'}
        />
      </StatStrip>

      <BoardGrid>
        <Board title="How it is set up" span={6}>
          <Facts
            list
            rows={[
              { k: 'Tunnel', v: <code>{app.egressContainer}</code> },
              { k: 'Port kept for it', v: <code>{app.egressHostPort ?? DASH}</code> },
              { k: 'Measured as', v: <code>{app.egressContainer}</code> },
            ]}
          />
          <p className={FOOT}>
            The app runs with <code>--network=container:{app.egressContainer}</code>, so it has no
            interfaces of its own. A private link can serve the app while its historical host port
            stays reserved for rollback.
          </p>
          <p className={FOOT}>
            Read from the gluetun exporter’s prometheus job rather than from gluetun’s control API,
            so it works the same for every instance and needs no per-app port table.
          </p>
        </Board>

        <Board title="What this protects" span={6}>
          <Facts
            list
            rows={[
              { k: 'What it sends', v: 'Through the tunnel' },
              { k: 'Tunnel down', v: 'The app is offline' },
              { k: 'Names (DNS)', v: 'Looked up in the tunnel' },
            ]}
          />
          <p className={FOOT}>
            If the tunnel drops, the app loses the network rather than falling back to the house
            connection. That is the point of borrowing the namespace instead of routing.
          </p>
        </Board>
      </BoardGrid>
    </>
  )
}
