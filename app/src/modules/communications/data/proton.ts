import type { Ctx } from '../../../core/ctx'
import { type AppResources, NO_RESOURCES } from '../../../lib/apps/metrics'
import { feedGap } from '../../../lib/dashboard/feed-gap'
import type { VersionGap } from '../../../lib/dashboard/github'
import { releases } from '../releases'
import { type BridgeReport, readBridge } from './bridge'
import type { BridgeLogs } from './bridge-logs'

// Communications › the Proton Mail tab: Bridge as its supervisor reports it (the
// status file, re-read live by server/communications.ts), the container around it from
// Prometheus, and its own warnings from Loki.

export type ProtonData = {
  metricsState?:
    | 'pending'
    | {
        current: 'available' | 'disabled' | 'unavailable'
        history: 'available' | 'disabled' | 'unavailable'
      }
  metricsAsOf?: number
  report: BridgeReport
  gap: VersionGap
  /** Where `gap.installed` came from: Bridge itself while it reports, else the pinned build. */
  versionFrom: 'bridge' | 'pin'
  resources: AppResources
  /** The last day of Bridge's warnings and errors. Null: Loki did not answer. */
  logState?: 'pending' | 'available' | 'unavailable' | 'disabled'
  logAsOf?: number
  logs: BridgeLogs | null
}

export async function loadProton(ctx: Ctx): Promise<ProtonData> {
  // The container's resources and Bridge's log lines are the controller's to
  // fill (`communications.proton.metrics`, `communications.proton.loki`).
  const report = await readBridge(ctx)
  const reported = report.reporting ? (report.status?.version ?? '') : ''
  const versionFrom = reported === '' ? 'pin' : 'bridge'
  const running = reported === '' ? (ctx.env('PROTON_BRIDGE_VERSION') ?? null) : reported
  // The release gap is the controller's feed reader's at `rust`
  // (`communications.proton.feeds`, lib/dashboard/feed-gap.ts).
  const gap = await feedGap('communications.proton.feeds', releases['proton-bridge'].repo, running)
  return {
    metricsState: 'pending' as const,
    report,
    gap,
    versionFrom,
    resources: NO_RESOURCES,
    logState: 'pending' as const,
    logs: null,
  }
}
