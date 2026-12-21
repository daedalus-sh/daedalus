import type { Ctx } from '../../core/ctx'

// Whether this box can run GitHub's runners: the host's `runner-github`
// verb (nix/stacks/daedalus/host/runner-github.sh) has its output directory
// mounted, which waits for the GitHub App. The controller's runner pass
// registers and removes them (agent/src/service/web/runners.rs, since wave
// 6.3.4); the Actions page asks only this.

/** Whether this box can register a runner: the verb's output directory is mounted. */
export function runnersConfigured(ctx: Pick<Ctx, 'env'>): boolean {
  return (ctx.env('RUNNER_JIT_DIR') ?? '') !== ''
}
