import type { Report, Roster, StatusDocument } from '../../host/controller/generated'
import type { NodeRow } from '../repo/nodes'

// The Claude tab (Apps › AI › Claude) for a machine that is not this box: its
// status document, its session's full Claude report — session names,
// working directories, ids, the environment id, the login's dates — and its
// roster of Claude sessions, as the machine pushed them up its link and the
// controller holds them. No Loki — the machine's own log stays on the machine.

export type NodeClaudeData = {
  node: NodeRow
  /** The status document, when the controller holds one. */
  status: StatusDocument | null
  /** The full report, when the machine's session has sent one. */
  report: Report | null
  /** Why there is no report, when the controller could not say. */
  reportError: string | null
  /** The roster, when the machine's session has sent one. */
  roster: Roster | null
  /** Why there is no roster, or null. */
  rosterMissing: string | null
  /** Why there is no status document, when there is none. */
  error: string | null
}
