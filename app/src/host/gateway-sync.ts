import type { Ctx } from '../core/ctx'
import { countCall } from './legacy-calls'

// The gateway sync: every offered provider's downloaded models, as LiteLLM
// routes, through LiteLLM's own model table. The controller runs it (wave
// 6.3.4: agent/src/controller/decisions/exec/gateway.rs, after every policy
// save and every five minutes), so LiteLLM's model list has one writer; since
// 6.3.6 the app's own reconcile is gone, and this process only asks.

export type SyncSummary = {
  at: number
  created: string[]
  updated: string[]
  deleted: string[]
  kept: string[]
  skipped: { alias: string; why: string }[]
  /**
   * No gateway, the providers or the gateway could not be read, or a write failed. The
   * run stopped there: writes before the failure stand, and the lists are empty.
   */
  error: string | null
}

/** How long "sync now" waits for the controller: its own wait, and a margin. */
const NOW_WAIT_MS = 5 * 60_000 + 5_000

async function atController(
  ctx: Pick<Ctx, 'controller'>,
  mode: 'last' | 'request' | 'now',
): Promise<SyncSummary | null> {
  const opts = mode === 'now' ? { waitMs: NOW_WAIT_MS } : undefined
  const { summary } = await ctx.controller.call('gateway.sync', { mode }, opts)
  return summary
}

/** The last sync's summary; null when it cannot be read. */
export async function readLastGatewaySync(
  ctx: Pick<Ctx, 'controller'>,
): Promise<SyncSummary | null> {
  return atController(ctx, 'last').catch(() => null)
}

/** One sync, now, awaited: a run the controller could not make reads as a failed one. */
export async function syncGateway(ctx: Pick<Ctx, 'controller'>): Promise<SyncSummary> {
  const failed = (error: string): SyncSummary => ({
    at: Date.now(),
    created: [],
    updated: [],
    deleted: [],
    kept: [],
    skipped: [],
    error,
  })
  try {
    return (await atController(ctx, 'now')) ?? failed('the controller did not run the sync in time')
  } catch (e) {
    return failed(e instanceof Error ? e.message : String(e))
  }
}

/** A sync soon, asked of the controller. Never throws — a save must not fail because the gateway did. */
export function requestGatewaySync(): void {
  countCall('job', 'gateway-sync:controller')
  void import('../core/ctx')
    .then(({ makeCtx }) => makeCtx())
    .then((ctx) => atController(ctx, 'request'))
    .catch(() => undefined)
}
