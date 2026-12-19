import type { Ctx } from '../../core/ctx'
import { releases } from '../../lib/dashboard/github'
import { allNodeRows, writePolicy } from '../../lib/repo/nodes'
import type { Result } from '../../lib/result'
import { pickRunnerAsset, RUNNER_REPO, storedPin } from '../../lib/runners'
import type { ProviderPin } from '../controller/generated'
import { machinesAtController, machinesWrite } from '../machines-door'

// The release of GitHub's runner each machine holds. GitHub stops giving jobs
// to a runner about two months behind, so the box follows the newest stable
// release by itself: nothing here waits for a click. Read through the
// stale-serving cache every changelog uses (lib/dashboard/github.ts), so a
// GitHub outage keeps the pin a machine already has.

/** The pin for a machine: the newest stable release's archive for its OS and processor. */
export async function resolveRunnerRelease(os: string, arch: string): Promise<Result<ProviderPin>> {
  const list = await releases(RUNNER_REPO)
  if (list === null) return { ok: false, reason: 'GitHub did not answer for the runner’s releases' }
  const newest = list.find((r) => r.draft !== true && r.prerelease !== true)
  if (newest === undefined) return { ok: false, reason: 'GitHub lists no runner release' }
  return pickRunnerAsset(
    {
      tag: newest.tag_name ?? '',
      assets: (newest.assets ?? []).map((a) => ({
        name: a.name ?? '',
        size: a.size ?? 0,
        digest: a.digest ?? null,
        url: a.browser_download_url ?? '',
      })),
    },
    os,
    arch,
  )
}

/** Who a pin the box moved is recorded under (the Machines card's "Last changed by"). */
const BY = 'daedalus (runner release)'

/**
 * Move every machine that runs runners onto the newest release, and tell the
 * controller when one moved. What could not be resolved keeps its pin and is
 * named in the answer.
 */
export async function refreshRunnerPins(
  ctx: Pick<Ctx, 'controller'>,
): Promise<{ moved: string[]; failed: { id: string; reason: string }[] }> {
  const moved: string[] = []
  const failed: { id: string; reason: string }[] = []
  for (const n of await allNodeRows()) {
    if (n.state !== 'approved' || n.policy.runners !== true) continue
    const pin = await resolveRunnerRelease(n.os, n.arch)
    if (!pin.ok) {
      failed.push({ id: n.id, reason: pin.reason })
      continue
    }
    const held = storedPin(n.policy.runnersPin)
    if (held !== undefined && held.url === pin.value.url && held.sha256 === pin.value.sha256) {
      continue
    }
    const changed = machinesAtController()
      ? await machinesWrite('runner_pin', { id: n.id, pin: pin.value })
      : await writePolicy(n.id, { set: { runnersPin: pin.value }, unset: [] }, BY)
    if (changed === true) {
      moved.push(n.id)
    }
  }
  if (moved.length > 0) {
    const { requestDesiredSync } = await import('../controller/nodes')
    requestDesiredSync(ctx)
  }
  return { moved, failed }
}
