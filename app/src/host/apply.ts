// What this app still reads of Apply: the status of the root helper's `apply`
// verb (host/root-verb.ts has the mechanics). The controller plans, approves
// and starts every Apply (controller/api/apply.rs, wave 6.5.4), and
// `daedalus-apply@<run>` does the privileged part (`daedalus-agent apply-run`
// over nix/stacks/daedalus/host/apply-run.sh, 6.5.6).

export type ApplyState = 'idle' | 'running' | 'done' | 'failed'

export type ApplyStatus = {
  id: string | null
  state: ApplyState
  phase: string
  error: string
  /** When the host agent took the request — null while idle. */
  startedAt: string | null
  finishedAt: string | null
  commit: string | null
  /** A `reboot-required` Apply the box has not booted since (readApplyStatus). Never in the file. */
  rebootPending?: boolean
}
