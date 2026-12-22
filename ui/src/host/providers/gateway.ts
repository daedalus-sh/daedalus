import type { ModelMode, ProviderKind } from '../../lib/providers/kinds'

export type GatewayRoute = {
  /** LiteLLM's id for the row. */
  id: string | null
  /** In the gateway's database (written through its API) rather than in config.yaml. */
  inDb: boolean
  /** The published name callers use. */
  alias: string
  /** `<provider>/<id>` — LiteLLM's transport and the upstream id. */
  upstream: string
  /** Host and port the route dials, or null when the route has no api_base. */
  host: string | null
  mode: ModelMode | string | null
  /** Set by the sync; a route without it is hand-written. */
  daedalus: {
    node: string
    kind: ProviderKind | string
    id: string
  } | null
}

export type GatewayRoutes = {
  configured: boolean
  routes: GatewayRoute[]
  error: string | null
}
