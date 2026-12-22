import type { SetDesiredOk } from './generated'

// The machines, as the app reads them through the controller: the agent on
// the box, which every other machine keeps one link to (agent/README.md "The
// link to the controller"). Since 6.3.6 the controller builds and sends the
// desired set itself, from the machines registry it owns, and keeps each
// machine's observed facts and DHCP lines (agent/src/service/machines_owner/
// tail.rs); this file only names a key and reads what the controller holds.

/** The controller's set, as the enrollment and pairing flows check it. */
export type DesiredSync = {
  at: string
  /** What the controller holds: id and state per key. */
  sent: { id: string; state: 'approved' | 'revoked' }[]
  skipped: { id: string; reason: string }[]
  answer: SetDesiredOk | null
  error: string | null
}
