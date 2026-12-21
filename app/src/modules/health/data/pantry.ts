import { pendingGap } from '../../../lib/dashboard/feed-gap'
import { EMPTY_GAP, type VersionGap } from '../../../lib/dashboard/github'
import { imageTag } from '../../../lib/dashboard/images'

// Health › Pantry: Grocy, and the MCP server that puts it on the gateway.
//
// The tab is shown while either half is enabled, so each half answers on its
// own: no Grocy means every Grocy number is null, and no MCP server means its
// version is.

export type PantryData = {
  version: string | null
  releaseDate: string | null
  gap: VersionGap
  missing: number | null
  due: number | null
  overdue: number | null
  expired: number | null
  /** Distinct products with stock on hand. */
  inStock: number | null
  chores: { total: number | null; overdue: number | null }
  tasks: { total: number | null; overdue: number | null }
  mcp: { version: string | null; gap: VersionGap }
}

/**
 * Grocy's numbers and its release gap are the controller's
 * (`health.pantry.grocy`, the modules reader with Grocy's key): it fills each
 * field this leaves at its failed-read value. 6.1.6 removed the app's reads and
 * the key. The MCP server's gap is its feed reader's (`health.pantry.feeds`).
 */
export async function loadPantry(): Promise<PantryData> {
  const mcpVersion = await imageTag('mcp-grocy')
  return {
    version: null,
    releaseDate: null,
    gap: EMPTY_GAP,
    missing: null,
    due: null,
    overdue: null,
    expired: null,
    inStock: null,
    chores: { total: null, overdue: null },
    tasks: { total: null, overdue: null },
    mcp: { version: mcpVersion, gap: pendingGap(mcpVersion) },
  }
}
