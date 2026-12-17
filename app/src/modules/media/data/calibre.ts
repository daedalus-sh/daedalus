import { controllerInput } from '../../../core/bridge'
import type { Ctx } from '../../../core/ctx'
import { type VersionGap, versionGap } from '../../../lib/dashboard/github'
import { imageTag } from '../../../lib/dashboard/images'
import serviceFeeds from '../../../lib/feeds.json'
import { getJson } from '../../../lib/http'

/* ── Calibre ──────────────────────────────────────────────────────────── */

/**
 * The book shelf, beside Jellyfin rather than in a "Books" section.
 *
 * Both are the END of a pipeline — the thing a person actually opens — and
 * everything after the rule on the tab row is machinery that fills them. The
 * shelf's downloader (Shelfmark) sits with the other downloaders, past that
 * rule, rather than beside it.
 */
export type CalibreData = {
  metricsState?: 'pending' | 'available' | 'disabled' | 'unavailable'
  metricsAsOf?: number
  version: string | null
  gap: VersionGap
  books: number | null
  authors: number | null
  series: number | null
  categories: number | null
  disk: { usedBytes: number | null; freeBytes: number | null }
  /** The MCP server that drives it from the gateway; built on the box, its version from nix. */
  mcp: { version: string | null; gap: VersionGap }
}

export async function loadCalibre(ctx: Ctx): Promise<CalibreData> {
  const version = await imageTag('calibre-web')
  const mcpVersion = ctx.env('CALIBRE_WEB_MCP_VERSION') || null
  const owned = controllerInput('media.calibre.stats')

  const [stats, disk, gap, mcpGap] = await Promise.all([
    // /opds is on calibre-web's forward-auth bypass and takes its own basic
    // auth (stacks/calibre-web), so this reads it with those credentials.
    owned
      ? null
      : getJson<{ books?: number; authors?: number; categories?: number; series?: number }>(
          `${ctx.hosts.base('calibre-web')}/opds/stats`,
          {
            headers: {
              Authorization: `Basic ${Buffer.from(
                `${ctx.secret('CALIBREWEB_USER')}:${ctx.secret('CALIBREWEB_PASS')}`,
              ).toString('base64')}`,
            },
          },
        ),
    { size: null, avail: null },
    imageTag('calibre-web').then((v) =>
      versionGap('crocodilestick/Calibre-Web-Automated', v, {
        tag: /^[Vv]?(\d+\.\d+\.\d+)$/,
      }),
    ),
    // Our own repository; its Updates row (fleet.manualPins) names the same.
    versionGap(serviceFeeds['mcp-calibre-web'].repo, mcpVersion),
  ])

  return {
    metricsState: 'pending' as const,
    version,
    gap,
    books: stats?.books ?? null,
    authors: stats?.authors ?? null,
    series: stats?.series ?? null,
    categories: stats?.categories ?? null,
    disk: {
      usedBytes: disk.size !== null && disk.avail !== null ? disk.size - disk.avail : null,
      freeBytes: disk.avail,
    },
    mcp: { version: mcpVersion, gap: mcpGap },
  }
}
