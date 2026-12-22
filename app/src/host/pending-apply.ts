import type { Ctx } from '../core/ctx'
import { type ApplyStatus, readApplyStatus } from './apply'

// Everything the next Apply would do, in the Apply bar's vocabulary — for the
// bar in the root layout, which every page without its own shows.
//
// An Apply writes every file and rebuilds once, so the bar has to say all of
// it wherever it is drawn: the apps that drifted from nix, the site document
// (settings, a service's cog, a game server's roster), and the machines. The
// changes are the controller's own preview (`apply.preview`, the planner since
// wave 6.5.4), so the bar cannot promise what the button would not do.

export type ApplyPlan = {
  changed: { name: string; fields: string[] }[]
  /** Names this very plan; an Apply sends it back and is refused if anything
   *  moved since. Null when there is nothing an Apply could carry now. */
  digest: string | null
}
export type PendingApply = ApplyPlan & { status: ApplyStatus }

export async function pendingApply(ctx: Pick<Ctx, 'controller'>): Promise<PendingApply> {
  const [preview, status] = await Promise.all([
    ctx.controller.call('apply.preview'),
    readApplyStatus(ctx),
  ])
  return { changed: preview.changed, digest: preview.digest, status }
}
