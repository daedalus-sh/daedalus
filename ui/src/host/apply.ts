// What this app still reads of Apply: the status of the root helper's `apply`
// verb (host/root-verb.ts has the mechanics). The controller plans, approves
// and starts every Apply (controller/api/apply.rs, wave 6.5.4), and
// `daedalus-apply@<run>` does the privileged part (`daedalus-agent apply-run`
// over nix/stacks/daedalus/host/apply-run.sh, 6.5.6).

export type ApplyState = 'idle' | 'running' | 'done' | 'failed'

/**
 * What a run left behind (apply_run.rs `Outcome`): stopped before its first
 * write, applied, waiting for a reboot, undone, not undone completely, or
 * applied with something not well. Empty while it runs, and for a run nobody
 * saw end.
 */
export type ApplyOutcome =
  | ''
  | 'unchanged'
  | 'applied'
  | 'needs-reboot'
  | 'put-back'
  | 'not-put-back'
  | 'unhealthy'

export type ApplyStatus = {
  id: string | null
  state: ApplyState
  phase: string
  outcome: ApplyOutcome
  /** The outcome in a sentence, with the next step when there is one. */
  note: string
  error: string
  /** When the host agent took the request — null while idle. */
  startedAt: string | null
  finishedAt: string | null
  commit: string | null
  /** A `reboot-required` Apply the box has not booted since (readApplyStatus). Never in the file. */
  rebootPending?: boolean
}
