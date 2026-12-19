import { eq, sql as expr } from 'drizzle-orm'
import { db } from '../../host/db'
import { checkPhone, enrollmentGeneration, enrollmentOwner } from '../../host/legacy-enrollment'
import { machinesAtController } from '../../host/machines-door'
import { nodes, nodeTokens } from '../../host/schema'
import { legacy } from './enrollment-handoff'
import { nodeById } from './nodes'

// The node API tokens' rows (host/node-tokens.ts is what they mean).

/** Store a node's token digest, replacing the one it had. */
export async function putNodeToken(nodeId: string, tokenHash: string): Promise<void> {
  const stored = await legacy('mint', false, async () => {
    await db
      .insert(nodeTokens)
      .values({ nodeId, tokenHash })
      .onConflictDoUpdate({
        target: nodeTokens.nodeId,
        set: { tokenHash, createdAt: new Date(), lastUsedAt: null },
      })
    return true
  })
  if (!stored) throw new Error('Enrollment is paused')
}

/**
 * `findNodeToken`'s row once the controller owns the machines (wave
 * 6.3.5): the token and the gate's phase here, the node from the
 * controller's registry, since `nodes` here is its copy and may stand still.
 */
async function tokenAtController(tokenHash: string) {
  const [t] = await db
    .select({
      tokenHash: nodeTokens.tokenHash,
      nodeId: nodeTokens.nodeId,
      phase: expr<string>`(SELECT phase FROM enrollment_handoff.gate WHERE singleton AND generation=${enrollmentGeneration()})`,
    })
    .from(nodeTokens)
    .where(eq(nodeTokens.tokenHash, tokenHash))
    .limit(1)
  if (t === undefined) return []
  const n = await nodeById(t.nodeId)
  if (n === undefined) return []
  return [
    {
      tokenHash: t.tokenHash,
      id: n.id,
      state: n.state as string,
      hostname: n.hostname,
      os: n.os,
      policy: n.policy,
      phase: t.phase,
    },
  ]
}

/** The token row with this digest, joined to the node that holds it. */
export async function findNodeToken(tokenHash: string): Promise<
  | {
      tokenHash: string
      id: string
      state: string
      hostname: string
      os: string
      displayName: string | null
    }
  | undefined
> {
  const [row] = machinesAtController()
    ? await tokenAtController(tokenHash)
    : await db
        .select({
          tokenHash: nodeTokens.tokenHash,
          id: nodes.id,
          state: nodes.state,
          hostname: nodes.hostname,
          os: nodes.os,
          policy: nodes.policy,
          phase: expr<string>`(SELECT phase FROM enrollment_handoff.gate WHERE singleton AND generation=${enrollmentGeneration()})`,
        })
        .from(nodeTokens)
        .innerJoin(nodes, eq(nodes.id, nodeTokens.nodeId))
        .where(eq(nodeTokens.tokenHash, tokenHash))
        .limit(1)
  if (row === undefined) return undefined
  const { policy, phase, ...rest } = row
  if (phase !== enrollmentOwner() || (phase !== 'legacy' && phase !== 'rust')) return undefined
  if (phase === 'rust' && !(await checkPhone(row.id, tokenHash))) return undefined
  return { ...rest, displayName: policy?.displayName?.trim() || null }
}

export async function setNodeTokenUsed(nodeId: string): Promise<void> {
  if (enrollmentOwner() !== 'legacy') return
  await db
    .update(nodeTokens)
    .set({ lastUsedAt: new Date() })
    .where(
      expr`${nodeTokens.nodeId}=${nodeId} AND EXISTS(SELECT 1 FROM enrollment_handoff.gate WHERE singleton AND phase='legacy' AND generation=${enrollmentGeneration()})`,
    )
}

/** Delete a node's token. True when it had one. */
export async function deleteNodeToken(nodeId: string): Promise<boolean> {
  return legacy('revoke', false, async () => {
    const gone = await db
      .delete(nodeTokens)
      .where(eq(nodeTokens.nodeId, nodeId))
      .returning({ id: nodeTokens.nodeId })
    return gone.length > 0
  })
}

/** Whether a node holds a token now. */
export async function hasNodeToken(nodeId: string): Promise<boolean> {
  const rows = await db
    .select({ id: nodeTokens.nodeId })
    .from(nodeTokens)
    .where(eq(nodeTokens.nodeId, nodeId))
    .limit(1)
  return rows.length > 0
}
