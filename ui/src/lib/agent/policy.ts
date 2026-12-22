import type { Command } from '../../host/controller/generated'

// What the box asks of a machine, as the machine hears it. The row's policy
// (host/node-policy.ts `NodePolicy`) holds more than the agent is told — names,
// hardware, which providers are offered and their models are the box's own
// business — so this is the one place that cuts it down to the agent's
// `DesiredPolicy` (agent/src/api/wire.rs), every key resolved.
//
// Pure: the controller's desired set (host/controller/nodes.ts) sends it, and
// the pages show the same defaults.

/** The agent's own defaults, which a key the policy leaves unset falls back to. */
export const POLICY_DEFAULTS = {
  awakeHold: true,
  claudeRemoteControl: true,
  santree: false,
  runners: false,
  gameReaders: true,
  /** Not the agent's: the controller's, for Machine Link Down. */
  alertLinkDown: true,
} as const

/** A Unicode control character (Cc), which the controller refuses in a name. */
export function hasControlChar(s: string): boolean {
  for (const ch of s) {
    const c = ch.codePointAt(0) ?? 0
    if (c <= 0x1f || (c >= 0x7f && c <= 0x9f)) return true
  }
  return false
}

/**
 * The one-shot instructions an admin can send a machine (link/wire.rs
 * `Command`, generated): its updater looks for a release now; its session
 * updates Claude Code, which interrupts nothing; its session restarts `claude
 * remote-control`, which ends every session under it — and resumes them by
 * itself once the server is back. A record over the generated union, so a
 * command the agent adds is a compile error here until it is listed.
 */
const COMMANDS: Record<Command, true> = {
  check_update: true,
  claude_update: true,
  claude_restart: true,
}
export const NODE_COMMANDS = Object.keys(COMMANDS) as Command[]

/**
 * How long a controller key rotation serves both keys before the old one
 * retires, as Settings › Machines offers it (link/rotation.rs takes 60 s to
 * 90 days). A week is the agent's own default: long enough for a machine
 * that is off for a few days to connect once and re-pin itself.
 */
export const ROTATION_GRACE = {
  '1d': { label: '1 day', secs: 86_400 },
  '7d': { label: '7 days', secs: 7 * 86_400 },
  '30d': { label: '30 days', secs: 30 * 86_400 },
} as const
export type RotationGrace = keyof typeof ROTATION_GRACE
export const ROTATION_GRACES = Object.keys(ROTATION_GRACE) as RotationGrace[]
