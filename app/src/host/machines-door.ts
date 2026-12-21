import type { NodeStanding } from './enroll'

// The controller owns the machines (wave 6.3.4; the only owner since 6.3.6,
// when the app's tables went). The writes the app still makes by itself (the
// row of a legacy log-in or pairing, a GitHub job, the runner notes) go to the
// controller's `machines.write` (agent/src/controller/decisions/exec/door.rs),
// by the row's column names; it answers what the repository function
// answers. Tunnels, codes, tickets and tokens stay the app's until 6.4.3.

export type MachinesWriteKind = 'approve' | 'restore' | 'pair_facts' | 'runner_job' | 'runner_notes'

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
