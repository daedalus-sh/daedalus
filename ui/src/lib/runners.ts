// GitHub Actions runners on the operator's machines, the pure half: which
// release of GitHub's runner a machine holds, the labels a machine answers
// to, which queued job a machine can take, and a runner's name. The agent
// runs the runner (agent/README.md "GitHub runners"); core/runners/ decides
// when; the host registers it (nix/stacks/daedalus/host/runner-github.sh).

/** The agent's MAX_PARALLEL_RUNNERS. */
export const MAX_PARALLEL = 4

/** How many runners a machine may run at once: the policy's number, held to the agent's bounds. */
export function parallelOf(n: number | undefined): number {
  if (n === undefined || !Number.isInteger(n)) return 1
  return Math.min(MAX_PARALLEL, Math.max(1, n))
}

// ── labels ─────────────────────────────────────────────────────────────────

// ── whose code ─────────────────────────────────────────────────────────────

// ── names ──────────────────────────────────────────────────────────────────

// ── matching ───────────────────────────────────────────────────────────────
