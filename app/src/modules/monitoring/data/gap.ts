import type { RunningVersion } from '../../../lib/dashboard/images'

// The monitoring tabs' release gaps are the controller's to fill
// (agent/src/service/web/daily/inputs.rs, through its feed reader), and so
// are the pins of the three services whose whole version is its input
// (`monitoring.jobs.version`, `monitoring.logs.alloy`,
// `monitoring.probes.version`). A tab leaves what a failed read gives here:
// no version, an empty gap (EMPTY_GAP), which the fill replaces.
export const UNREAD: RunningVersion = { version: null, source: 'unknown', revision: null }
