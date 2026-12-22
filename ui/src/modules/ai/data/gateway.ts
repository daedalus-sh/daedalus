import type { GatewayRoutes } from '../../../host/providers/gateway'
import type { LitellmData } from './litellm'

export type GatewayData = LitellmData & {
  routing: GatewayRoutes
  /** Node id → the name the pages use, for grouping the routes. */
  machineNames: Record<string, string>
}
