import type { Ctx } from '../../core/ctx'
import type { NodeSummary, Summary } from '../../host/controller/generated'
import type { NodeRead } from '../../host/controller/nodes'
import { householdMacs } from '../../host/dhcp-hosts'
import { fingerprintOf } from '../../host/enroll'
import { controllerRows } from '../../host/machines-rows'
import { nodes } from '../../host/machines-shapes'
import type { NodePolicy, NodeState } from '../../host/schema'
import { type DeviceFacts, isLightOs, keptDeviceFacts } from '../agent/light'
import type { NodeForFile } from '../nodes-file'
import { netNameOf } from '../nodes-file'
import { DEFAULT_PORT, NODE_PROVIDER_KINDS, type ProviderKind } from '../providers/kinds'

// The machines the box has decided about, and what it asks of each: the
// controller's rows since wave 6.3.4, and its alone since 6.3.6 (the app's
// `nodes` table is gone; host/machines-shapes.ts keeps its shape, which is
// the shape the controller answers in). A row carries the decision, the
// policy Settings › Machines sets, and the machine's last-known facts.
// Whether a machine is connected, and its Claude summary, are the
// controller's word, joined in on every read.
//
// The app writes none of it: a sighting, a machine's own policy request and
// a phone's device facts are the controller's to keep (6.3.6,
// agent/src/service/machines_owner/tail.rs).

/** Every row, from the controller's registry (host/machines-rows.ts). */
async function everyNode(): Promise<(typeof nodes.$inferSelect)[]> {
  return controllerRows('nodes', nodes)
}

const byJoined = (a: typeof nodes.$inferSelect, b: typeof nodes.$inferSelect): number =>
  a.firstSeenAt.getTime() - b.firstSeenAt.getTime() || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0)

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
  /** What a light node last said about itself; null for every other machine. */
  device: DeviceFacts | null
}

/** The providers a row could offer, every key resolved, for site/nodes.json and the page. */
export function providersOf(p: NodePolicy): Record<ProviderKind, { port: number; offer: boolean }> {
  return Object.fromEntries(
    NODE_PROVIDER_KINDS.map((k) => [
      k,
      { port: p.providers?.[k]?.port ?? DEFAULT_PORT[k], offer: p.providers?.[k]?.offer ?? false },
    ]),
  ) as Record<ProviderKind, { port: number; offer: boolean }>
}

function row(
  n: typeof nodes.$inferSelect,
  household: ReadonlySet<string>,
  seen: Map<string, NodeSummary> | null,
): NodeRow {
  const s = seen?.get(n.id)
  const policy = n.policy ?? {}
  const heard = s?.last_seen == null ? Number.NaN : Date.parse(s.last_seen)
  const lastSeen = Math.max(n.lastSeenAt.getTime(), Number.isFinite(heard) ? heard : 0)
  return {
    id: n.id,
    publicKey: n.publicKey,
    fingerprint: fingerprintOf(n.publicKey),
    state: n.state,
    hostname: n.hostname,
    name: policy.displayName?.trim() || n.hostname,
    netName: netNameOf(n),
    namedByHousehold: n.mac !== null && household.has(n.mac.toLowerCase()),
    os: n.os,
    arch: n.arch,
    agentVersion: s?.agent_version ?? n.agentVersion,
    mac: n.mac,
    lanIp: s?.lan_ip ?? n.lanIp,
    firstSeenAt: n.firstSeenAt.toISOString(),
    lastSeenAt: new Date(lastSeen).toISOString(),
    approvedAt: n.approvedAt?.toISOString() ?? null,
    approvedBy: n.approvedBy,
    revokedAt: n.revokedAt?.toISOString() ?? null,
    policy,
    policyChangedBy: n.policyChangedBy,
    policyChangedAt: n.policyChangedAt?.toISOString() ?? null,
    connected: seen === null ? null : s?.connected === true,
    claude: s?.claude ?? null,
    lastSeenAgo: (Date.now() - lastSeen) / 1000,
    light: isLightOs(n.os),
    device: keptDeviceFacts(n.device),
  }
}

/** The controller's list by id; null when it cannot be read, and every link is then unknown. */
async function seenById(ctx: Pick<Ctx, 'controller'>): Promise<Map<string, NodeSummary> | null> {
  const list = await ctx.controller.call('nodes.list').catch(() => null)
  return list === null ? null : new Map(list.nodes.map((s) => [s.id, s]))
}

/**
/**
 * Every decided machine, with the controller's word joined in. `seen` is the
 * controller's list when the caller has already asked for it (null: it could
 * not be read); left out, it is asked here.
 */
export async function listNodes(
  ctx: Pick<Ctx, 'controller'>,
  seen?: readonly NodeSummary[] | null,
): Promise<NodeRow[]> {
  // In the order they joined, and never by when they last spoke: a picker
  // whose pills swap places between two loads because one machine spoke a
  // second later reads as a race, not as a list.
  const [all, household, byId] = await Promise.all([
    everyNode().then((all) => all.sort(byJoined)),
    householdMacs(),
    seen === undefined ? seenById(ctx) : seen === null ? null : new Map(seen.map((s) => [s.id, s])),
  ])
  return all.map((n) => row(n, household, byId))
}

/**
 * One decided machine, with what the controller said of it (host/controller/
 * nodes.ts `readNode`): one it has not heard of is not connected, one it
 * could not be asked about is unknown.
 */
export async function getNode(id: string, read: NodeRead): Promise<NodeRow | null> {
  const [n, household] = await Promise.all([nodeById(id), householdMacs()])
  if (n === undefined) return null
  const seen =
    read.detail !== null ? new Map([[id, read.detail]]) : read.answered ? new Map() : null
  return row(n, household, seen)
}

export type NodeRecord = typeof nodes.$inferSelect

export async function nodeById(id: string): Promise<NodeRecord | undefined> {
  return (await everyNode()).find((n) => n.id === id)
}

export async function allNodeRows(): Promise<NodeRecord[]> {
  return everyNode()
}

/** What an Apply writes to site/nodes.json: the approved nodes, resolved (lib/nodes-file.ts). */
export async function nodesForFile(): Promise<NodeForFile[]> {
  const all = (await everyNode()).filter((n) => n.state === 'approved')
  // Nothing nix builds reads a phone: no name on the network, no provider.
  return all
    .filter((n) => !isLightOs(n.os))
    .map((n) => ({
      id: n.id,
      name: netNameOf(n),
      os: n.os,
      providers: providersOf(n.policy ?? {}),
    }))
}

/**
 * Every row as the controller renders site/nodes.json from it
 * (host/nodes-file-sync.ts): the decision and the facts the file is made of,
 * nothing else. The controller resolves them exactly as `nodesForFile` does.
 */
export async function fileRows() {
  return (await everyNode()).map((n) => ({
    id: n.id,
    state: n.state,
    os: n.os,
    hostname: n.hostname,
    policy: n.policy,
  }))
}
