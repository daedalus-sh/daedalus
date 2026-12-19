import type { NodeStanding } from './enroll'

// Wave 6.3.4, dormant: once the controller owns the machines
// (`fleet.daedalus.machinesOwner = "rust"`, which sets this process's
// DAEDALUS_MACHINES_OWNER), `nodes` is its passive copy and the app writes
// no row of it. The writes the app makes by itself (a sighting, a machine's
// own policy request, a phone's device facts, the row of a log-in or a
// pairing) go to the controller's `machines.write`
// (agent/src/controller/decisions/exec/door.rs), by the row's column
// names; it answers what the repository function answers. Unset, or
// `node`, every write stays the repository's own, as before. Tunnels,
// codes, tickets and tokens stay the app's until 6.4.3.

/** Whether the controller writes the machines' rows. */
export const machinesAtController = (): boolean => process.env.DAEDALUS_MACHINES_OWNER === 'rust'

export type MachinesWriteKind =
  | 'observed'
  | 'policy_request'
  | 'runner_pin'
  | 'device'
  | 'approve'
  | 'restore'
  | 'pair_facts'
  | 'runner_job'
  | 'runner_notes'

/**
 * One write through the controller; its answer. Throws when it refuses.
 * The repository writes that call this hold no Ctx, so the controller is
 * taken from one made here: core/ctx.ts is the one place that hands it out.
 */
export async function machinesWrite(
  kind: MachinesWriteKind,
  input: Record<string, unknown>,
): Promise<unknown> {
  const { makeCtx } = await import('../core/ctx')
  const ctx = await makeCtx()
  const { value } = await ctx.controller.call('machines.write', { kind, input })
  return value
}

const iso = (d: Date | null): string | null => (d === null ? null : d.toISOString())
const date = (v: unknown): Date | null => (typeof v === 'string' ? new Date(v) : null)

/** A standing as the door takes it, by column. */
export function standingColumns(s: NodeStanding): Record<string, unknown> {
  return {
    state: s.state,
    approved_at: iso(s.approvedAt),
    approved_by: s.approvedBy,
    revoked_at: iso(s.revokedAt),
  }
}

/** A standing the door answered, or null for a row the write made. */
export function standingOf(v: unknown): NodeStanding | null {
  if (v === null || typeof v !== 'object') return null
  const r = v as Record<string, unknown>
  if (r.state !== 'approved' && r.state !== 'revoked') {
    throw new Error(`a machine's standing is approved or revoked, not ${String(r.state)}`)
  }
  return {
    state: r.state,
    approvedAt: date(r.approved_at),
    approvedBy: typeof r.approved_by === 'string' ? r.approved_by : null,
    revokedAt: date(r.revoked_at),
  }
}

/** The columns a sighting moved (host/controller/nodes.ts `observedFacts`), by name. */
export function observedColumns(facts: {
  hostname?: string
  os?: string
  arch?: string
  agentVersion?: string
  mac?: string | null
  lanIp?: string | null
  lastSeenAt?: Date
}): Record<string, unknown> {
  const out: Record<string, unknown> = {}
  if (facts.hostname !== undefined) out.hostname = facts.hostname
  if (facts.os !== undefined) out.os = facts.os
  if (facts.arch !== undefined) out.arch = facts.arch
  if (facts.agentVersion !== undefined) out.agent_version = facts.agentVersion
  if (facts.mac !== undefined) out.mac = facts.mac
  if (facts.lanIp !== undefined) out.lan_ip = facts.lanIp
  if (facts.lastSeenAt !== undefined) out.last_seen_at = facts.lastSeenAt.toISOString()
  return out
}
