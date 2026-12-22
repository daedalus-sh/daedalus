import type { CommitGap, VersionGap } from '../../../lib/dashboard/github'

/**
 * One VPN egress tunnel.
 *
 * Assembled from three sources that each know something the others cannot:
 * nix (what the tunnel is for, when its key dies, where the runbook is),
 * gluetun's control API (where it currently comes out), and prometheus (how
 * reliable it has been, and what is riding it right now).
 */
type Tunnel = {
  key: string
  subject: string
  container: string
  exporter: string
  provider: string
  runbook: string
  portForwarding: boolean
  up: boolean | null
  /** Days until the WireGuard key expires. Negative once it has. */
  expiryDays: number
  keyExpiry: string
  /** Where this tunnel surfaces, from gluetun's public-IP lookup. */
  exit: {
    ip: string | null
    country: string | null
    city: string | null
    region: string | null
    org: string | null
    timezone: string | null
  }
  /** The provider-forwarded port, when this instance asks for one. */
  port: number | null
  /** Share of the last 7 days the tunnel reported itself up. */
  uptime7d: number | null
  /** Same, per day, oldest first — the shape a drop actually has. */
  daily: {
    date: string
    uptime: number
  }[]
  /** Containers sharing this netns, so they lose the network with it. */
  tenants: {
    name: string
    up: boolean | null
  }[]
}

export type OutboundData = {
  tunnels: Tunnel[]
  /**
   * The software, which is shared by every tunnel on the page.
   *
   * Every instance `mkGluetunInstance` creates reads the same two pins,
   * `fleet.gluetun.image` and `fleet.gluetun.exporterImage` — so however many
   * tunnels are declared, they are always the same two builds. Reporting them
   * per tunnel would print the same answer twice and invite the reader to
   * check whether they differ.
   */
  gluetun: CommitGap
  exporter: VersionGap
  note: string | null
}
