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
