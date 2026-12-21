import type { Ctx } from '../../../core/ctx'
import { pendingGap } from '../../../lib/dashboard/feed-gap'
import type { ResolverData } from './dns'

// Network › DNS, the resolver: pi-hole's FTL. The controller reads every FTL
// endpoint through its host reader and fills each field this leaves at its
// failed-read value (`network.dns.{upstreams,summary,ftl,cache,types,history,
// store,blocking}`, agent/src/service/web/daily/inputs/host.rs): 6.1.6 removed
// the app's own reads.
export async function loadResolver(ctx: Ctx): Promise<ResolverData> {
  const version = ctx.env('PIHOLE_VERSION') ?? null
  return {
    version,
    // The release gap is the controller's feed reader's
    // (`network.dns.feeds`, lib/dashboard/feed-gap.ts).
    gap: pendingGap(version),
    blocking: { on: null, resumesIn: null },
    answered: { local: 0, cached: 0, forwarded: 0, blocked: 0 },
    queries: { total: null, perSecond: null, blockedPct: null },
    clients: { total: null, active: null },
    lists: { gravity: null, allowed: null, denied: null },
    cache: { size: null, inserted: null, evicted: null, expired: null },
    upstreams: [],
    types: [],
    history: [],
    store: { queries: null, sinceSeconds: null, bytes: null },
  }
}
