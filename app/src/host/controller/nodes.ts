import { createHash } from 'node:crypto'
import type { Ctx } from '../../core/ctx'
import type { NodeDetail, SetDesiredOk } from './generated'
import { ControllerError } from './wire'

// The machines, as the app reads them through the controller: the agent on
// the box, which every other machine keeps one link to (agent/README.md "The
// link to the controller"). Since 6.3.6 the controller builds and sends the
// desired set itself, from the machines registry it owns, and keeps each
// machine's observed facts and DHCP lines (agent/src/service/machines_owner/
// tail.rs); this file only names a key and reads what the controller holds.

/** A machine's id: the first sixteen hex characters of SHA-256(public key). */
export function nodeIdOf(publicKeyHex: string): string {
  return createHash('sha256').update(Buffer.from(publicKeyHex, 'hex')).digest('hex').slice(0, 16)
}

/** The controller's set, as the enrollment and pairing flows check it. */
export type DesiredSync = {
  at: string
  /** What the controller holds: id and state per key. */
  sent: { id: string; state: 'approved' | 'revoked' }[]
  skipped: { id: string; reason: string }[]
  answer: SetDesiredOk | null
  error: string | null
}

/** How long the controller takes to send a changed registry: one tick of its loop, and a margin. */
const SETTLE_MS = 3_000

/**
 * The set the controller holds, read once it has had a tick to send a row
 * just written: the controller sends the set when the registry changes, so
 * this waits and reads rather than sending.
 */
export async function controllerSet(
  ctx: Pick<Ctx, 'controller'>,
  settleMs = SETTLE_MS,
): Promise<DesiredSync> {
  await new Promise((r) => setTimeout(r, settleMs))
  const at = new Date().toISOString()
  try {
    const { nodes } = await ctx.controller.call('nodes.list')
    const sent = nodes.flatMap((n) =>
      n.state === 'approved' || n.state === 'revoked' ? [{ id: n.id, state: n.state }] : [],
    )
    return { at, sent, skipped: [], answer: null, error: null }
  } catch (e) {
    return {
      at,
      sent: [],
      skipped: [],
      answer: null,
      error: e instanceof Error ? e.message : String(e),
    }
  }
}

/**
 * One machine as the controller holds it — with `full`, its telemetry and
 * providers document too — or why not, in words a page can print after the
 * machine's name. `answered` says the controller was asked: a machine it has
 * not heard of is one it answered about.
 */
export type NodeRead = { detail: NodeDetail | null; error: string | null; answered: boolean }

export async function readNode(
  ctx: Pick<Ctx, 'controller'>,
  id: string,
  full = false,
): Promise<NodeRead> {
  try {
    return {
      detail: await ctx.controller.call('nodes.get', { id, full }),
      error: null,
      answered: true,
    }
  } catch (e) {
    if (e instanceof ControllerError && e.code === 'not_found') {
      return {
        detail: null,
        error: 'not connected, and the controller has not heard from it since it started',
        answered: true,
      }
    }
    return {
      detail: null,
      error: `the controller: ${e instanceof Error ? e.message : String(e)}`,
      answered: false,
    }
  }
}
