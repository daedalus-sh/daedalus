import type { Ctx } from '../../../core/ctx'
import { feedGap } from '../../../lib/dashboard/feed-gap'
import type { VersionGap } from '../../../lib/dashboard/github'
import serviceFeeds from '../../../lib/feeds.json'

/* ── Ryot ─────────────────────────────────────────────────────────────── */

/**
 * The watch log: what was seen, played and thought of it. The version is the
 * pin's tag, handed in by nix through fleet.dashboard, because Ryot's API sits
 * behind the Pocket ID gate and this page reads none of it.
 *
 * Ryot tags patch releases (10.5.x, the security fixes) without publishing a
 * GitHub Release for them, so the running version can be newer than the
 * newest release here, with no notes of its own.
 *
 * Its MCP server is our own repository, built on the box from the flake input
 * of the same name; its Updates row (fleet.manualPins) names the same.
 */
export type RyotData = {
  version: string | null
  gap: VersionGap
  mcp: { version: string | null; gap: VersionGap }
}

export async function loadRyot(ctx: Ctx): Promise<RyotData> {
  const version = ctx.env('RYOT_VERSION') || null
  const mcpVersion = ctx.env('RYOT_MCP_VERSION') || null
  // Both release gaps are the controller's feed reader's at `rust`
  // (`media.ryot.feeds`, lib/dashboard/feed-gap.ts).
  const [gap, mcpGap] = await Promise.all([
    feedGap('media.ryot.feeds', 'IgnisDa/ryot', version),
    feedGap('media.ryot.feeds', serviceFeeds['mcp-ryot'].repo, mcpVersion),
  ])
  return { version, gap, mcp: { version: mcpVersion, gap: mcpGap } }
}
