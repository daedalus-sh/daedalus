import { readFile } from 'node:fs/promises'
import { join } from 'node:path'
import type { Ctx } from '../../core/ctx'
import { isRecord } from '../../lib/is-record'
import type { Result } from '../../lib/result'

// The app's side of the host's `runner-github` verb
// (nix/stacks/daedalus/host/runner-github.sh): ask root to register one
// just-in-time runner on a repository, or to remove one. The App's key
// and its tokens never enter this container. What comes back from a
// registration is the runner's one-job config, read from the directory only
// root writes and handed straight to the machine that will run it
// (core/runners/dispatch.ts). It is never logged, stored or returned to a page.

const VERB = 'runner-github'
/** The unit's own two minutes, and the helper's minute. */
const WAIT_MS = 185_000

/** Whether this box can register a runner: the verb's output directory is mounted, which waits for the GitHub App. */
export function runnersConfigured(ctx: Pick<Ctx, 'env'>): boolean {
  return (ctx.env('RUNNER_JIT_DIR') ?? '') !== ''
}

async function run(
  ctx: Pick<Ctx, 'controller'>,
  payload: Record<string, unknown>,
): Promise<Result<string>> {
  try {
    const r = await ctx.controller.call(
      'root.run',
      { verb: VERB, selectors: {}, payload: JSON.stringify(payload) },
      { waitMs: WAIT_MS },
    )
    if (r.outcome === 'done') return { ok: true, value: r.run }
    return { ok: false, reason: r.detail === '' ? 'the host did not say why' : r.detail }
  } catch (e) {
    return { ok: false, reason: e instanceof Error ? e.message : String(e) }
  }
}

export type Registered = { githubId: number; jitconfig: string }

/** Register `name` on `repo` with `labels`. The config in the answer is a credential. */
export async function registerRunner(
  ctx: Pick<Ctx, 'controller' | 'env'>,
  /** `run`: the workflow run the runner is started for, which the host checks. */
  input: { repo: string; run: number; name: string; labels: string[] },
): Promise<Result<Registered>> {
  const dir = ctx.env('RUNNER_JIT_DIR') ?? ''
  if (dir === '') return { ok: false, reason: 'this box has no GitHub App' }
  const ran = await run(ctx, { op: 'jit', ...input })
  if (!ran.ok) return ran
  let raw: unknown
  try {
    raw = JSON.parse(await readFile(join(dir, `${ran.value}.json`), 'utf8'))
  } catch {
    return { ok: false, reason: 'the host registered the runner but its config could not be read' }
  }
  if (
    !isRecord(raw) ||
    raw.name !== input.name ||
    typeof raw.runnerId !== 'number' ||
    typeof raw.jitconfig !== 'string' ||
    raw.jitconfig === ''
  ) {
    return { ok: false, reason: 'the host’s answer is not a runner config' }
  }
  return { ok: true, value: { githubId: raw.runnerId, jitconfig: raw.jitconfig } }
}

/** Remove a registration. A runner that took its job is already gone, which is success. */
export async function removeRunner(
  ctx: Pick<Ctx, 'controller'>,
  input: { repo: string; githubId: number },
): Promise<Result<null>> {
  const ran = await run(ctx, { op: 'remove', repo: input.repo, runner: input.githubId })
  return ran.ok ? { ok: true, value: null } : ran
}
