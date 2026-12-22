import type { ProviderKind } from '../lib/providers/kinds'
import type { ModelPolicies } from '../lib/providers/policy'
import type { PowerWanted, ProviderPin } from './controller/generated'

/** What the box has decided about a machine's key (the controller's row). */
export type NodeState = 'approved' | 'revoked'

/**
 * One provider on a node: where it listens, whether to offer it, what to call
 * its models — and its lifecycle, which the agent hears (lib/agent/policy.ts
 * `wirePolicy`): the release the box pinned (the agent takes no
 * `provider_install` of another), whether it should run, and whether it
 * starts on its own. The controller's install and power flows write those three
 * (6.3.6); a save that leaves them out keeps them
 * (the controller's `keep_lifecycle`, agent/src/controller/decisions.rs).
 */
export type ProviderPolicy = {
  port?: number
  offer?: boolean
  models?: ModelPolicies
  pin?: ProviderPin
  wanted?: PowerWanted
  alwaysOn?: boolean
}

/**
 * The per-node policy. Every key optional: the agent's defaults stand for
 * a key that is not set, and the page shows those defaults as the value.
 */
export type NodePolicy = {
  /** What the pages call the machine instead of its hostname. */
  displayName?: string
  /**
   * What the pages call a phone's watch (lib/agent/accessory.ts), which has no
   * row of its own: unset, the name the watch reports. Only the pages read
   * it; neither the controller nor the phone ever hears it.
   */
  watchName?: string
  /**
   * What the machine is called ON THE NETWORK: a DNS label
   * (lib/nodes-file.ts NODE_NAME_RE), unique among approved nodes. Unset,
   * the hostname slugified. pi-hole gives the lease this name (the box
   * writes the dnsmasq line, machines_owner/tail.rs), and nix reads it from
   * site/nodes.json.
   */
  name?: string
  /**
   * Add the machine's current address to its dnsmasq line, so the pool
   * keeps handing it that address. Off, the name follows whatever lease
   * the machine gets. No page sets this yet.
   */
  pinAddress?: boolean
  /**
   * The providers this machine offers and on which port, by kind
   * (lib/providers/kinds.ts NODE_PROVIDER_KINDS). `offer` false keeps the
   * provider out of site/nodes.json (nothing on the box dials it) without
   * forgetting the port; an absent key means the kind's own default port
   * and not offered. The agent hears the port, never `offer` nor `models`
   * — the per-model curation (alias, offered, mode; lib/providers/policy.ts)
   * is the gateway sync's to read.
   */
  providers?: Partial<Record<ProviderKind, ProviderPolicy>>
  /** Hold the machine awake. The agent's default is true. */
  awakeHold?: boolean
  /** Run `claude remote-control` in the user's session. The agent's default is true. */
  claudeRemoteControl?: boolean
  /** The directory the server runs in. Unset, the tray picks the most recently used trusted project. */
  claudeWorkdir?: string
  /**
   * santree on this machine may open its projects on the box: the agent
   * pipes it to the session host, whose allow-list the controller writes from
   * this. A shell on the box. Unset is off.
   */
  santree?: boolean
  /**
   * Machine Link Down alerts when this machine's link to the controller is
   * down. The controller labels it in /nodes/metrics; the machine never
   * hears it. Unset is on: off suits a laptop that sleeps or leaves home.
   */
  alertLinkDown?: boolean
  /**
   * The League of Legends reader on this machine and the picture of its
   * window (Daedalus 1.0 wave 6.3.7). Unset is on; the machine's own `allow`
   * list can still refuse it.
   */
  gameReaders?: boolean
  /**
   * The integrations read on this machine, by module id. One left out follows
   * its manifest's default (`settings.machines`).
   */
  integrations?: Record<string, boolean>
  /**
   * The agent release the box applies on this machine, `<major>.<minor>.<patch>`
   * (Daedalus 1.0 wave 6.3.8). The agent keeps the newest signed release ready
   * and installs one only when this names it, never an older one; unset, it
   * installs nothing (an agent before 0.40.0 installs the newest by itself).
   */
  agentPin?: string
  /**
   * The parts nothing in the machine reports — case, cooler, power supply —
   * chosen from lib/hardware/catalog.ts by id. Only the pages read these;
   * the agent never hears them.
   */
  hardware?: { case?: string; cooler?: string; psu?: string; finish?: string }
  /**
   * The machine runs GitHub Actions runners for the box (core/runners/): a
   * job of a repository the GitHub App is installed on runs there as the
   * machine's logged-in user. Unset is off.
   */
  runners?: boolean
  /** How many run at once; unset is one (lib/runners.ts `parallelOf`). */
  runnersParallel?: number
  /**
   * The release of GitHub's runner for this machine, which the box moves to
   * the newest by itself (machines_owner/tail.rs). No page sets it.
   */
  runnersPin?: ProviderPin
}
