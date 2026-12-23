import type { Summary } from '../../host/controller/generated'
import type { NodePolicy, NodeState } from '../../host/node-policy'
import type { DeviceFacts } from '../agent/light'

// The machines the box has decided about, and what it asks of each: the
// controller's rows since wave 6.3.4, and its alone since 6.3.6 (the app's
// `nodes` table is gone; host/machines-shapes.ts keeps its shape, which is
// the shape the controller answers in). A row carries the decision, the
// policy Devices › Add and manage sets, and the machine's last-known facts.
// Whether a machine is connected, and its Claude summary, are the
// controller's word, joined in on every read.
//
// The app writes none of it: a sighting, a machine's own policy request and
// a phone's device facts are the controller's to keep (6.3.6,
// agent/src/service/machines_owner/tail.rs).

export type NodeRow = {
  id: string
  publicKey: string
  /** The key as people compare it: what the machine's menu bar and santree show. */
  fingerprint: string
  state: NodeState
  hostname: string
  /** The policy's display name, or the hostname. */
  name: string
  /** What it is called on the network: the policy's label, or the hostname's slug. */
  netName: string
  /**
   * The household's encrypted reservations already name this MAC: the box
   * writes no line for it, and the name in effect is theirs (host/dhcp-hosts.ts).
   */
  namedByHousehold: boolean
  os: string
  arch: string
  agentVersion: string
  mac: string | null
  lanIp: string | null
  firstSeenAt: string
  lastSeenAt: string
  approvedAt: string | null
  approvedBy: string | null
  revokedAt: string | null
  policy: NodePolicy
  /** Who changed the policy last (an admin's label, or `node:<id>` for the machine itself), and when. */
  policyChangedBy: string | null
  policyChangedAt: string | null
  /**
   * Its link is up at the controller right now; null when the controller
   * could not be asked. Unknown is not "not connected": the box cannot see
   * the machine, which says nothing about the machine.
   */
  connected: boolean | null
  /** Claude Code there, from the controller's summary; null without one. */
  claude: Summary | null
  /** Seconds since the controller last heard from it (resolved on the server; the page streams). */
  lastSeenAgo: number
  /** A phone or tablet (lib/agent/light.ts): connected while its app is open, and briefly when iOS wakes it to report. */
  light: boolean
  /** A phone paired with a code: its level and its revocation are an owner's (lib/phones.ts), and no machine's decision is for it. */
  paired?: true
  /** What a light node last said about itself; null for every other machine. */
  device: DeviceFacts | null
}
