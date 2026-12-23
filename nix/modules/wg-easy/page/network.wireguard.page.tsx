import { Segmented } from '@daedalus/ui/components/controls'
import { PageState } from '@daedalus/ui/components/parts'
import { Dot } from '@daedalus/ui/components/viz'
import type { NetworkData } from '@daedalus/ui/modules/network/data'
import { SWITCH_BAR, tone } from '@daedalus/ui/modules/network/view/shared'
import { useState } from 'react'
import { DdnsView } from './ddns'
import { CfTunnelView } from './tunnel'
import { WireguardView } from './wireguard'

// Server › Network › Coming in: the three ways into the house from outside, one at a time. The switch
// says which of them is not well, so a broken one is seen without opening it.

export type Inbound = Extract<NetworkData, { tab: 'wireguard' }>

export default function InboundView({ data }: { data: Inbound }) {
  const [route, setRoute] = useState<'direct' | 'tunnel' | 'wireguard'>('tunnel')
  const { wireguard, tunnel, ddns } = data
  const vpn = wireguard.counts.configured === null ? null : wireguard.counts.configured > 0
  const web = tunnel.status === null ? null : tunnel.status === 'healthy'
  // Not knowing one of the two addresses is no fault.
  const address =
    ddns.resolved === null || ddns.actual === null ? null : ddns.resolved === ddns.actual
  const says =
    web === false
      ? 'Cloudflare does not reach the server: public addresses do not open'
      : address === false
        ? `${ddns.host} leads to an old address`
        : web === null || address === null || vpn === null
          ? 'Not every way in could be read now'
          : 'All three ways in are open'
  const metrics = data.metricsState
  const missing =
    metrics === undefined || metrics === 'pending'
      ? null
      : metrics.current === 'disabled'
        ? 'Measuring is turned off, so there are no figures here.'
        : metrics.current !== 'available'
          ? 'The figures could not be read now.'
          : metrics.history !== 'available'
            ? 'The figures of the last days could not be read now.'
            : null
  return (
    <>
      <PageState>
        <span className="inline-flex items-center gap-2">
          <Dot
            state={
              web === false || address === false
                ? 'bad'
                : web === null || address === null || vpn === null
                  ? 'off'
                  : 'ok'
            }
          />
          {says}
        </span>
      </PageState>
      <div className={SWITCH_BAR}>
        <Segmented
          value={route}
          onChange={setRoute}
          label="Way in"
          options={[
            { value: 'tunnel', label: 'Public addresses', dot: tone(web) },
            { value: 'wireguard', label: 'VPN', dot: tone(vpn) },
            { value: 'direct', label: 'Games and others', dot: tone(address) },
          ]}
        />
      </div>
      {route !== 'direct' && missing !== null && (
        <p role="status" className="m-0 mb-9 text-muted-foreground text-ui">
          {missing}
        </p>
      )}
      {route === 'tunnel' ? (
        <CfTunnelView t={tunnel} />
      ) : route === 'direct' ? (
        <DdnsView d={ddns} />
      ) : (
        <WireguardView d={wireguard} />
      )}
    </>
  )
}
