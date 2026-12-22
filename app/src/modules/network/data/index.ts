import type { TabPayload } from '../../../lib/modules/tabs'
import type { manifest } from '../manifest'
import type { DhcpData } from './dhcp'
import type { DnsData } from './dns'
import type { GeneralData } from './general'
import type { InterceptData } from './intercept'
import type { OutboundData } from './outbound'
import type { TraefikData } from './proxy'
import type { InboundData } from './wireguard'

export type Tabs = {
  general: GeneralData
  wireguard: InboundData
  proxy: TraefikData
  dns: DnsData
  dhcp: DhcpData
  outbound: OutboundData
  intercept: InterceptData
}

export type NetworkData = TabPayload<typeof manifest, Tabs>
