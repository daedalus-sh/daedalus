import type { Ctx } from '../core/ctx'
import { type ApplyStatus, readApplyStatus } from './apply'
import { currentChanges } from './apply-flow'

// Everything the next Apply would do, in the Apply bar's vocabulary — for the
// bar in the root layout, which every page without its own shows.
//
// An Apply writes every file and rebuilds once, so the bar has to say all of
// it wherever it is drawn: the apps that drifted from nix, the site document
// (settings, a service's cog, a game server's roster), and the machines. It
// is the Apply's own `currentChanges()`, so the bar cannot promise what the
// button would not do.

export type PendingApply = {
  changed: { name: string; fields: string[] }[]
  status: ApplyStatus
}

export async function pendingApply(ctx: Pick<Ctx, 'controller'>): Promise<PendingApply> {
  // With the controller as the planner (wave 6.5.4) the changes are its
  // preview; the status is the same file either way.
  const { applyByController } = await import('./contract/domains/apply')
  if (await applyByController()) {
    const [preview, status] = await Promise.all([
      ctx.controller.call('apply.preview'),
      readApplyStatus(ctx),
    ])
    return { changed: preview.changed, status }
  }
  const [{ changed, nodesFile, compare }, status] = await Promise.all([
    currentChanges(),
    readApplyStatus(ctx),
  ])
  const running = status.state === 'running' ? status.phase : null
  const blocked =
    running !== null
      ? `an apply is already running (${running})`
      : nodesFile.text === null
        ? nodesFile.fields.join(' ')
        : null
  compare(ctx, 'bar', running, blocked)
  return { changed, status }
}
