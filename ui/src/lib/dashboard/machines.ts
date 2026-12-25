import type {
  Job,
  MachineUnknownRun,
  NodeSummary,
  RotationInfo,
  StatusDocument,
} from '../../host/controller/generated'
import type { DesiredSync } from '../../host/controller/nodes'
import type { SessionHostLine } from '../../host/session-host'
import type { NodeRow } from '../repo/nodes'

// The other machines, as Devices › Add and manage lists them — here rather than
// in a module's data tree because Settings is a route, not a dashboard
// module, and it reaches the box the way the module loaders do, through a
// Ctx.
//
// Two sources, one list, joined on the key's id. The nodes table holds the
// machines the box has decided about — approved or revoked — with their
// policy; the controller (the agent on the box every machine links to)
// holds who is connected now, and the keys that connected and wait for a
// decision. A waiting key has no row until an owner approves it, and its
// card shows the six digits the machine shows too, compared first.

export type Machine = {
  /** The decided row, once there is one. */
  node: NodeRow | null
  /** A key the controller holds pending, with no row yet. */
  pending: NodeSummary | null
  /** The machine's status document, while the controller holds one. */
  status: StatusDocument | null
  /** What it is, from its telemetry; null without one. */
  shape: MachineShape | null
}

/** What the telemetry says the machine IS, for the settings that depend on it. */
export type MachineShape = {
  /** "laptop" | "desktop" | …, from the chassis. */
  form: string | null
  /** The model or board product: "Mac15,7", "B650 AORUS ELITE AX". */
  model: string | null
}

/** The controller as an install command needs it: where to dial, which key to pin. */
export type ControllerView =
  | {
      reachable: true
      version: string
      /** The first `host:port` it advertises; null when it listens for no machine. */
      address: string | null
      /** The key to pin: during a rotation, already the new one. */
      fingerprint: string
      /** The rotation under way, or null. */
      rotation: RotationInfo | null
    }
  | { reachable: false; error: string }

/** Who holds the list of who belongs (agent/src/controller/who.rs `Page`). */
export type WhoPage = {
  /** The recovery key gave the settings to another computer. */
  overruled: boolean
  /** Computers without the list yet. */
  without: { name: string; connected: boolean }[]
  /** Removed at Unix seconds `at`, and who has not heard. */
  removed: { name: string; at: number; waiting: string[] }[]
}

export type MachinesData = {
  /** The domain a node's name sits under, as the box publishes it. */
  lanDomain: string
  controller: ControllerView
  /** The last desired-state sync, as the controller answered it. */
  sync: DesiredSync | null
  /** The session host's line; null on a box without one. */
  sessionHost: SessionHostLine | null
  /** The computer that answers this, which never joined; null when it could not be read. */
  here: {
    name: string
    os: string
    system: string
    version: string
    /** The jobs it does for every other. */
    holds: Job[]
    fingerprint: string
  } | null
  machines: Machine[]
  /** Why the controller's list of machines could not be read, when it could not. */
  listError: string | null
  /**
   * Machine changes sent without an answer, with nothing to show whether
   * they ran (wave 6.3.4): never sent again, so the operator re-issues one
   * if needed. Empty unless the controller owns the machines.
   */
  unknownRuns: MachineUnknownRun[]
  /** Null on a home without a list. */
  who: WhoPage | null
}
