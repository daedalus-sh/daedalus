import type { Ctx } from '../../core/ctx'
import type { ModelMode, ProviderKind } from '../../lib/providers/kinds'

// The gateway's routing table, as LiteLLM answers `/model/info`: every
// published name, what it forwards to, and — for the routes the sync
// wrote — which node and provider it came from. The controller reads it
// (`ai.gateway.routes`, `ai.providers.routing`: the modules reader, with the
// routes' own key) and fills it into the tabs; 6.1.6 removed the app's read.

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
  daedalus: { node: string; kind: ProviderKind | string; id: string } | null
}

const UNANSWERED = 'the gateway did not answer /model/info'

export type GatewayRoutes = {
  configured: boolean
  routes: GatewayRoute[]
  error: string | null
}

/**
 * The table as an unanswered read leaves it, which the controller's fill
 * replaces; `configured: false` on a box without a gateway, which it keeps.
 */
export function gatewayRoutes(ctx: Pick<Ctx, 'gateway'>): GatewayRoutes {
  return ctx.gateway === null
    ? { configured: false, routes: [], error: null }
    : { configured: true, routes: [], error: UNANSWERED }
}
