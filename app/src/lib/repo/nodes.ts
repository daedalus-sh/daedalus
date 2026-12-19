import { and, asc, eq, ne, or, type SQL, sql } from 'drizzle-orm'
import type { Ctx } from '../../core/ctx'
import type { NodeSummary, Summary } from '../../host/controller/generated'
import type { DecidedRow, NodeRead } from '../../host/controller/nodes'
import { db } from '../../host/db'
import { householdMacs } from '../../host/dhcp-hosts'
import { fingerprintOf } from '../../host/enroll'
import { machinesAtController, machinesWrite, observedColumns } from '../../host/machines-door'
import { controllerRows } from '../../host/machines-rows'
import { type NodePolicy, type NodeState, nodes } from '../../host/schema'
import { type DeviceFacts, isLightOs, keptDeviceFacts } from '../agent/light'
import type { NodeForFile } from '../nodes-file'
import { netNameOf } from '../nodes-file'
import { DEFAULT_PORT, NODE_PROVIDER_KINDS, type ProviderKind } from '../providers/kinds'

// The nodes table: the machines the box has decided about, and what it asks
// of each. A row is born when an admin approves a key the controller holds
// pending (`insertEnrolled`), and carries the decision, the policy Settings ›
// Machines sets, and the machine's last-known facts — kept from what the
// controller observed (`writeObserved`), because the controller forgets
// everything when it restarts and the DHCP lines and the pages
// still need an address and a name. Whether a machine is connected, and its
// Claude summary, are the controller's word, joined in on every read.
//
// This file is the rows: what a decision, a policy save or a sighting WRITES.
// What follows each — the desired-state sync, the gateway, the DHCP lines, a
// tunnel released — is core/nodes.ts.

/**
 * Every row of `nodes`: the controller's registry once it owns the
 * machines (host/machines-rows.ts, wave 6.3.5), whose copy here may stand
 * still; the table otherwise.
 */
async function everyNode(): Promise<(typeof nodes.$inferSelect)[]> {
  return machinesAtController() ? controllerRows('nodes', nodes) : db.select().from(nodes)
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
    machinesAtController()
      ? everyNode().then((all) => all.sort(byJoined))
      : db.select().from(nodes).orderBy(asc(nodes.firstSeenAt), asc(nodes.id)),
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
  if (machinesAtController()) return (await everyNode()).find((n) => n.id === id)
  const [n] = await db.select().from(nodes).where(eq(nodes.id, id)).limit(1)
  return n
}

export async function allNodeRows(): Promise<NodeRecord[]> {
  return everyNode()
}

/** What the controller's desired set is built from (host/controller/nodes.ts `desiredSet`). */
export async function decidedRows(): Promise<DecidedRow[]> {
  if (machinesAtController()) {
    return (await everyNode()).map((n) => ({
      id: n.id,
      publicKey: n.publicKey,
      state: n.state,
      policy: n.policy,
      hostname: n.hostname,
      lanIp: n.lanIp,
      os: n.os,
    }))
  }
  return db
    .select({
      id: nodes.id,
      publicKey: nodes.publicKey,
      state: nodes.state,
      policy: nodes.policy,
      hostname: nodes.hostname,
      lanIp: nodes.lanIp,
      os: nodes.os,
    })
    .from(nodes)
}

/**
 * The hostname of another approved machine already called `name` on the
 * network, or null. Only the rows whose label is `name`, or who have none and
 * so go by their hostname's slug, are read.
 */
export async function netNameTakenBy(name: string, exceptId: string): Promise<string | null> {
  // The controller's rows are filtered here: the same candidates, and the
  // name on the network decides below either way.
  const candidates = machinesAtController()
    ? (await everyNode()).filter((n) => n.id !== exceptId && n.state === 'approved')
    : await db
        .select()
        .from(nodes)
        .where(
          and(
            ne(nodes.id, exceptId),
            eq(nodes.state, 'approved'),
            or(sql`${nodes.policy}->>'name' = ${name}`, sql`${nodes.policy}->>'name' IS NULL`),
          ),
        )
  // A phone has no name on the network: nothing gives it a lease line.
  return candidates.find((n) => !isLightOs(n.os) && netNameOf(n) === name)?.hostname ?? null
}

/**
 * One change to a policy, by key: the keys in `set` take their values, the
 * keys in `unset` go back to the agent's defaults, and every other key is
 * left as it is in the row. A key's value is replaced whole (`providers`,
 * `hardware` included). Every writer patches — the page, a machine asking
 * from its menu bar, the santree grant — so two of them changing different
 * keys at once never undo each other: per key, the last writer wins.
 */
export type PolicyPatch = { set: NodePolicy; unset: readonly (keyof NodePolicy)[] }

/** The SQL a patch writes: `(policy - unset…) || set`, the row's other keys kept. */
export function policyPatchSql(p: PolicyPatch): SQL {
  const removed = p.unset.map((k) => sql` - ${k}::text`)
  return sql`(${nodes.policy}${sql.join(removed, sql``)}) || ${JSON.stringify(p.set)}::jsonb`
}

/** The columns a patch writes: the policy, and who changed it when. */
function patched(p: PolicyPatch, by: string) {
  return { policy: policyPatchSql(p), policyChangedBy: by, policyChangedAt: new Date() }
}

/** Who a change asked for from the machine itself is recorded under. */
export const byNode = (id: string): string => `node:${id}`

/** Patch a row's policy, recorded under `by`. True when the id named a row. */
export async function writePolicy(id: string, p: PolicyPatch, by: string): Promise<boolean> {
  const updated = await db
    .update(nodes)
    .set(patched(p, by))
    .where(eq(nodes.id, id))
    .returning({ id: nodes.id })
  return updated.length > 0
}

/**
 * Write the keys a machine asked for into its own row, as the machine — only
 * an approved row, and only when it does not hold them already. The row
 * written, or undefined when nothing changed.
 */
export async function writePolicyRequest(
  id: string,
  set: NodePolicy,
): Promise<{ id: string; hostname: string; policy: NodePolicy | null } | undefined> {
  if (machinesAtController()) {
    const row = await machinesWrite('policy_request', { id, set })
    return row === null
      ? undefined
      : (row as { id: string; hostname: string; policy: NodePolicy | null })
  }
  const [changed] = await db
    .update(nodes)
    .set(patched({ set, unset: [] }, byNode(id)))
    .where(
      and(
        eq(nodes.id, id),
        eq(nodes.state, 'approved'),
        sql`NOT (${nodes.policy} @> ${JSON.stringify(set)}::jsonb)`,
      ),
    )
    .returning({ id: nodes.id, hostname: nodes.hostname, policy: nodes.policy })
  return changed
}

/** santree on, only while the row is approved and still holds `publicKey`. */
export async function writeSantreeOn(id: string, publicKey: string, by: string): Promise<boolean> {
  const changed = await db
    .update(nodes)
    .set(patched({ set: { santree: true }, unset: [] }, by))
    .where(and(eq(nodes.id, id), eq(nodes.state, 'approved'), eq(nodes.publicKey, publicKey)))
    .returning({ id: nodes.id })
  return changed.length > 0
}

export async function setApproved(id: string, by: string): Promise<boolean> {
  const updated = await db
    .update(nodes)
    .set({ state: 'approved', approvedAt: new Date(), approvedBy: by, revokedAt: null })
    .where(eq(nodes.id, id))
    .returning({ id: nodes.id })
  return updated.length > 0
}

/** A new approved row for a key the controller held pending; false when the key has one. */
export async function insertEnrolled(
  v: {
    id: string
    publicKey: string
    hostname: string
    os: string
    arch: string
    agentVersion: string
    mac: string | null
    lanIp: string | null
  },
  by: string,
): Promise<boolean> {
  const now = new Date()
  const made = await db
    .insert(nodes)
    .values({
      ...v,
      state: 'approved',
      firstSeenAt: now,
      lastSeenAt: now,
      approvedAt: now,
      approvedBy: by,
    })
    .onConflictDoNothing()
    .returning({ id: nodes.id })
  return made.length > 0
}

export async function setRevoked(id: string): Promise<boolean> {
  const updated = await db
    .update(nodes)
    .set({ state: 'revoked', revokedAt: new Date() })
    .where(eq(nodes.id, id))
    .returning({ id: nodes.id })
  return updated.length > 0
}

export async function deleteNode(id: string): Promise<boolean> {
  const gone = await db.delete(nodes).where(eq(nodes.id, id)).returning({ id: nodes.id })
  return gone.length > 0
}

/** The columns a sighting moved, per row (host/controller/nodes.ts `observedFacts`), in one transaction. */
export async function writeObserved(
  moved: readonly { id: string; facts: Partial<NodeRecord> }[],
): Promise<void> {
  if (moved.length === 0) return
  if (machinesAtController()) {
    await machinesWrite('observed', {
      rows: moved.map((m) => ({ id: m.id, facts: observedColumns(m.facts) })),
    })
    return
  }
  await db.transaction(async (tx) => {
    for (const m of moved) await tx.update(nodes).set(m.facts).where(eq(nodes.id, m.id))
  })
}

/** What an Apply writes to site/nodes.json: the approved nodes, resolved (lib/nodes-file.ts). */
export async function nodesForFile(): Promise<NodeForFile[]> {
  const all = machinesAtController()
    ? (await everyNode()).filter((n) => n.state === 'approved')
    : await db.select().from(nodes).where(eq(nodes.state, 'approved'))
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
  if (machinesAtController()) {
    return (await everyNode()).map((n) => ({
      id: n.id,
      state: n.state,
      os: n.os,
      hostname: n.hostname,
      policy: n.policy,
    }))
  }
  return db
    .select({
      id: nodes.id,
      state: nodes.state,
      os: nodes.os,
      hostname: nodes.hostname,
      policy: nodes.policy,
    })
    .from(nodes)
}

/** Keep what a light node last said about itself (lib/agent/light.ts). */
export async function writeDevice(id: string, device: DeviceFacts): Promise<void> {
  if (machinesAtController()) {
    await machinesWrite('device', { id, device })
    return
  }
  await db.update(nodes).set({ device }).where(eq(nodes.id, id))
}
