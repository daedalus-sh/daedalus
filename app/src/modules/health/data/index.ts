import type { Ctx } from '../../../core/ctx'
import serviceFeeds from '../../../lib/feeds.json'
// The Health module's data half: a person's record and the services that feed
// it, a tab per subject. The tab order and the rule on it are ../manifest.ts's;
// Pantry's loader is ./pantry.ts.

import { feedGap } from '../../../lib/dashboard/feed-gap'
import type { VersionGap } from '../../../lib/dashboard/github'
import { imageTag } from '../../../lib/dashboard/images'
import { defineLoader, type TabPayload } from '../../../lib/modules/tabs'
import { manifest } from '../manifest'
import { releases } from '../releases'
import { loadPantry, type PantryData } from './pantry'

export type Tabs = {
  // The record is drawn and fed by its module's own page (D19).
  record: object
  pantry: PantryData
  nutrition: NutritionData
  training: TrainingData
}
export type HealthData = TabPayload<typeof manifest, Tabs>

export const load = defineLoader<typeof manifest, Tabs, 'record'>(
  manifest,
  {
    pantry: loadPantry,
    nutrition: loadNutrition,
    training: loadTraining,
  },
  ['record'],
)

// Nutrition's two gaps and Training's are the controller's feed reader's at
// `rust` (`health.nutrition.feeds`, `health.training.feeds`; lib/dashboard/feed-gap.ts).

/* ── Nutrition: the Yazio MCP server ─────────────────────────────────── */

/**
 * Two npm packages in one locally built image — the stdio server and the
 * supergateway that fronts it — and nix pins both versions, handed in through
 * fleet.dashboard. Each falls behind on its own, so each gets its own gap.
 */
type NutritionData = {
  version: string | null
  gap: VersionGap
  supergateway: { version: string | null; gap: VersionGap }
}

async function loadNutrition(ctx: Ctx): Promise<NutritionData> {
  const version = ctx.env('YAZIO_MCP_VERSION') || null
  const supergateway = ctx.env('SUPERGATEWAY_VERSION') || null
  const [gap, sgGap] = await Promise.all([
    feedGap('health.nutrition.feeds', serviceFeeds['mcp-yazio'].repo, version),
    feedGap('health.nutrition.feeds', serviceFeeds['supergateway'].repo, supergateway),
  ])
  return { version, gap, supergateway: { version: supergateway, gap: sgGap } }
}

/* ── Training: the Hevy MCP server ───────────────────────────────────── */

type TrainingData = { version: string | null; gap: VersionGap }

async function loadTraining(): Promise<TrainingData> {
  const version = await imageTag('mcp-hevy')
  return {
    version,
    gap: await feedGap(
      'health.training.feeds',
      'chrisdoc/hevy-mcp',
      version,
      releases['mcp-hevy']?.opts,
    ),
  }
}
