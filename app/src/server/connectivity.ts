import { readFn } from './fn'

// Settings › Network, Inbound and Outbound (wave 6.6.5).
//
// The effective record (each web app's reach and sign-in, each VPN exit and
// its tenants, each direct client's approved forward proxies) and the source
// that won each choice come from the host's export, which only the controller
// reads (agent/src/service/web/connectivity.rs). Node answers null, and the
// two sections stay hidden, until `network.effective` runs in Rust.

export type Reach = 'home' | 'public'
export type SignIn = 'box' | 'own' | 'none'

export type InboundRoute = {
  hostname: string
  reach: Reach
  signIn: SignIn
  /** `module`: its own default. `site`: site.json's legacy switch. `network`: network.json. */
  reachSource: string
  signInSource: string
  allows: { ownLogin: boolean; boxLogin: boolean; allowPublic: boolean }
}

export type Exit = {
  /** The vault entry that holds its config: a name, never the contents. */
  vault: string | null
  keyExpiry: string | null
  tenants: string[]
}

export type ExitRun = {
  app: string | null
  exit: string
  /** The exits this run may move to; one means it is pinned. */
  eligible: string[]
  source: string
  /** Per exit: what else restarts when this run moves there. */
  restartByExit: Record<string, string[]>
}

export type ForwardProxy = { allowed: string[]; selected: string | null }

export type NetworkEffective = {
  inbound: Record<string, InboundRoute>
  exits: Record<string, Exit>
  runs: Record<string, ExitRun>
  proxies: Record<string, ForwardProxy>
}

export const fetchNetworkEffective = readFn.handler(
  async (): Promise<NetworkEffective | null> => null,
)
