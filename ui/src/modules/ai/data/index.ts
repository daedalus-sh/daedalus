import type { ConsumersData } from './consumers'
import type { GatewayData } from './gateway'
import type { HermesAgentData } from './hermes-agent'
import type { ProvidersData } from './providers'

export type Tabs = {
  providers: ProvidersData
  gateway: GatewayData
  consumers: ConsumersData
  'hermes-agent': HermesAgentData
}
