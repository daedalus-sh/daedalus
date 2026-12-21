import { eq, lt, or } from 'drizzle-orm'
import { db } from '../../host/db'
import type { EnrollStore, NodeStanding } from '../../host/enroll'
import {
  machinesWrite,
  standingOf as standingAnswered,
  standingColumns,
} from '../../host/machines-door'
import { enrollCodes, nodeTunnels } from '../../host/schema'
import { legacy } from './enrollment-handoff'
import { nodeById } from './nodes'

// The database under a Mac's log-in (host/enroll.ts): the node's standing,
// which wg-easy client is whose, and the single-use codes.

const standingOf = (n: {
  state: NodeStanding['state']
  approvedAt: Date | null
  approvedBy: string | null
  revokedAt: Date | null
}): NodeStanding => ({
  state: n.state,
  approvedAt: n.approvedAt,
  approvedBy: n.approvedBy,
  revokedAt: n.revokedAt,
})

async function standing(id: string): Promise<NodeStanding | null> {
  // The controller's registry (wave 6.3.5; its alone since 6.3.6).
  const n = await nodeById(id)
  return n === undefined ? null : standingOf(n)
}

export const enrollStore: EnrollStore = {
  legacy,
  standing,

  // The node's row is the controller's write; the tunnel and the code stay
  // here (host/machines-door.ts).
  approve: async (r) =>
    standingAnswered(
      await machinesWrite('approve', {
        id: r.id,
        public_key: r.publicKey,
        hostname: r.hostname,
        os: r.os,
        arch: r.arch,
        agent_version: r.agentVersion,
        by: r.by,
      }),
    ),

  restore: async (id, prior) => {
    await machinesWrite('restore', { id, prior: prior === null ? null : standingColumns(prior) })
  },

  tunnelOf: async (id) => {
    const [t] = await db.select().from(nodeTunnels).where(eq(nodeTunnels.nodeId, id)).limit(1)
    return t === undefined ? null : { clientId: t.clientId, address: t.address }
  },

  setTunnel: async (id, t) => {
    await db
      .insert(nodeTunnels)
      .values({ nodeId: id, clientId: t.clientId, address: t.address })
      .onConflictDoUpdate({
        target: nodeTunnels.nodeId,
        set: { clientId: t.clientId, address: t.address, createdAt: new Date() },
      })
  },

  deleteTunnel: async (id) => {
    await db.delete(nodeTunnels).where(eq(nodeTunnels.nodeId, id))
  },

  putCode: async (row) => {
    // Codes nobody redeemed go with the next one made: this machine's, and any expired.
    await db.transaction(async (tx) => {
      await tx
        .delete(enrollCodes)
        .where(or(eq(enrollCodes.nodeId, row.nodeId), lt(enrollCodes.expiresAt, new Date())))
      await tx.insert(enrollCodes).values(row)
    })
  },

  takeCode: async (hash) => {
    const [row] = await db.delete(enrollCodes).where(eq(enrollCodes.codeHash, hash)).returning()
    return row ?? null
  },
}

/** Retention: delete the codes past their expiry nobody redeemed. Returns how many went. */
export async function pruneExpiredEnrollCodes(now: Date): Promise<number> {
  return legacy<number>('prune', 0, async () => {
    const rows = await db
      .delete(enrollCodes)
      .where(lt(enrollCodes.expiresAt, now))
      .returning({ hash: enrollCodes.codeHash })
    return rows.length
  })
}
