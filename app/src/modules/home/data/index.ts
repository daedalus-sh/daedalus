import { controllerInput } from '../../../core/bridge'
import type { Ctx } from '../../../core/ctx'
// The Home module's data half: the household's own things, a tab per service,
// each answering what version is running, whether that is current, and what
// the service itself says is wrong. The tab order and the rule on it are
// ../manifest.ts's; Sign-in's loader is ./signin.ts.

import { feedGap } from '../../../lib/dashboard/feed-gap'
import { EMPTY_GAP, type VersionGap, versionGap } from '../../../lib/dashboard/github'
import { imageVersion, type RunningVersion } from '../../../lib/dashboard/images'
import { getJson } from '../../../lib/http'
import { defineLoader, type TabPayload } from '../../../lib/modules/tabs'
import { manifest } from '../manifest'
import { type IdpData, loadIdp } from './signin'

// House, Photos and Files are drawn and fed by their modules' own pages (D19):
// each module's `page/` in the box's config. Their payloads are the pages'.
export type Tabs = {
  house: object
  photos: object
  files: object
  signin: IdpData
  finance: FinanceData
  tools: ToolsData
}
export type HomeData = TabPayload<typeof manifest, Tabs>

export const load = defineLoader<typeof manifest, Tabs, 'house' | 'photos' | 'files'>(
  manifest,
  { signin: loadIdp, finance: loadFinance, tools: loadTools },
  ['house', 'photos', 'files'],
)

/* ── Finance: Wealthfolio ─────────────────────────────────────────────── */

/**
 * Wealthfolio, which publishes nothing to read.
 *
 * Every path under its hostname returns the single-page app; the API behind it
 * is session-authenticated, and the session is a browser's. So this tab is the
 * version (from the image — see `imageVersion`), the gap and the log.
 */
type FinanceData = { running: RunningVersion; gap: VersionGap }

async function loadFinance(): Promise<FinanceData> {
  const running = await imageVersion('wealthfolio')
  // The release gap is the controller's feed reader's at `rust`
  // (`home.finance.feeds`, lib/dashboard/feed-gap.ts).
  return {
    running,
    gap: await feedGap('home.finance.feeds', 'wealthfolio/wealthfolio', running.version),
  }
}

/* ── Tools: Stirling-PDF ──────────────────────────────────────────────── */

type ToolsData = {
  version: string | null
  gap: VersionGap
  /** What its own health endpoint says, in its own word. */
  status: string | null
}

async function loadTools(ctx: Ctx): Promise<ToolsData> {
  // While the controller fills `home.tools.stirling` (the modules reader),
  // Stirling-PDF is not read here: what a failed read gives, which the
  // controller's fill replaces, gap included.
  const owned = controllerInput('home.tools.stirling')
  const body = owned
    ? null
    : await getJson<{ version?: string; status?: string }>(
        `${ctx.hosts.base('stirling-pdf')}/api/v1/info/status`,
      )
  const version = body?.version ?? null
  return {
    version,
    gap: owned ? EMPTY_GAP : await versionGap('Stirling-Tools/Stirling-PDF', version),
    status: body?.status ?? null,
  }
}
