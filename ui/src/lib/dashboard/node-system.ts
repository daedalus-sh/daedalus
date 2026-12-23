import type { ProviderReport, StatusDocument, Telemetry } from '../../host/controller/generated'
import type { DeviceAccessory } from '../agent/light'
import type { NodeRow } from '../repo/nodes'
import type { BoardReleases } from './board-releases'
import type { BrowserLatest } from './browser-releases'
import type { AppleOsReleases } from './ios-releases'
import type { MacReleases } from './macos-releases'

// The System page for a machine that is not this box, the same tabs the
// box draws for itself (components/device/machine.tsx): what the controller
// holds for the machine — its status document and the full telemetry
// document it pushed up its link (agent/src/telemetry.rs: drive serials,
// the heaviest processes, the services that are down, the OS's pending
// updates) — and the box's own Prometheus for the six-hour processor
// history it has scraped from the controller's `/nodes/metrics`, which
// serves every connected machine's telemetry labelled by node id.
//
// One read serves every tab. The tabs are a way of reading one document,
// not five requests. A machine that is not connected shows what the
// controller last heard from it, and nothing once the controller has
// restarted since.

/** A phone's watch: what the phone last said about it, and Apple's list past its watchOS when asked for. */
export type NodeAccessory = DeviceAccessory & {
  /** Null when not asked for, or when the watch has not said which watchOS it runs. */
  releases: AppleOsReleases | null
}

export type NodeSystemData = {
  node: NodeRow
  status: StatusDocument | null
  /** The full document; null before the machine's first sample reached the controller. */
  telemetry: Telemetry | null
  /**
   * What the machine's agent read from its providers (agent/src/node/providers/),
   * as it last reported them; null until it has.
   */
  providers: ProviderReport[] | null
  /**
   * The maker's BIOS releases, read only for the Motherboard tab (it asks a
   * download host on the internet, which the other tabs have no use for).
   */
  releases: BoardReleases | null
  /** The vendors' current stable per installed browser, read only for the Chromium tab. */
  browserLatest: BrowserLatest[] | null
  /** What Apple has shipped past the running macOS, read only for the macOS tab. */
  macos: MacReleases | null
  /** What Apple has shipped past a phone's or tablet's OS, read only for its Software tab. */
  ios: AppleOsReleases | null
  /**
   * A phone's paired watch, from its live sample when the controller holds
   * one and from what the box kept when it does not; empty for every other
   * machine. Its `releases` are read only for /api/v1's page of the phone;
   * the web draws the watch as a machine of its own (./accessory-system.ts).
   */
  accessories: NodeAccessory[]
  /** Processor busy, six hours at two-minute steps, from the box's Prometheus. */
  cpuSpark: number[]
  error: string | null
}
