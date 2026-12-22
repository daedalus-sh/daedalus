import { getRequest } from '@tanstack/react-start/server'
import type { Result } from '../lib/result'
import { type Actor, NO_ACTOR_REASON, NOT_ADMIN_REASON } from './auth'
import { type ControllerPerson, controllerPerson } from './controller-person'

// Who may CHANGE this box, as opposed to who is signed in.
//
// The seam reaches this module only through server/fn.ts's `adminOnly`, with
// `await import`.
//
// THE CONTROLLER DECIDES FIRST. Since wave 6.4.5 the panel has no sign-in of
// its own: the controller's session (agent/src/service/web/access.rs) checks
// every operation's role before forwarding it, and tells this process who the
// browser is (core/controller-person.ts). An owner is an admin here; a member
// or a guest carries that role and nothing more. This module is defence in
// depth at the thing that actually writes.
//
// MACHINE CALLERS DO NOT USE THE GATE ABOVE. /api/v1 (a node's token)
// authenticates something that has no session to carry a role. It keeps its
// own auth, and since it drives the same write flows as the buttons it
// reaches its own narrow door at the bottom of this file (assertMachineActor).
// /mcp is the controller's alone (6.9.5), the GitHub webhook too (6.8.6).

/** What an authorization decision knows. */
export type Authorization = {
  /** The controller's role for a person who is not an owner. */
  role?: 'member' | 'guest'
  /** The signed-in actor, or the refusal from the identity gate. */
  actor: Actor
  /** Whether the person is an owner. */
  admin: boolean
}

/** The decision the controller's word yields. */
export function personAuthorization(person: ControllerPerson | null): Authorization {
  if (person === null) return { actor: { ok: false, reason: NO_ACTOR_REASON }, admin: false }
  const actor: Actor = { ok: true, value: person.username }
  return person.role === 'owner'
    ? { actor, admin: true }
    : { actor, admin: false, role: person.role }
}

/** The decision for the request this server function is running inside. */
export async function authorize(): Promise<Authorization> {
  return personAuthorization(controllerPerson(getRequest()))
}

/** Whether the controller names a person for this request: the request gate's question. */
export async function signedIn(request: Request): Promise<boolean> {
  return controllerPerson(request) !== null
}

/**
 * Turn a decision into the actor a mutation may proceed with, or the sentence
 * it refuses with.
 *
 * Order matters: an absent identity is reported as an absent identity even
 * when the role check would also have failed, because "you are not signed in"
 * and "you are not an owner" send the operator to different places.
 */
export function allow(decision: Authorization): Result<string> {
  if (!decision.actor.ok) return decision.actor
  if (!decision.admin) return { ok: false, reason: NOT_ADMIN_REASON }
  return decision.actor
}

/** The gate most mutations want: the actor, or the refusal, in one call. */
async function requireAdmin(): Promise<Result<string>> {
  return allow(await authorize())
}

/**
 * The gate as an assertion: the actor, or a throw.
 *
 * This is the form every `adminFn` runs (server/fn.ts `adminOnly`), and the
 * choice is deliberate. lib/result.ts's
 * rule is `throw` when the caller can do nothing and `Result` when the refusal
 * is an answer worth rendering — and a refusal here is the first kind. The
 * controller refuses a non-owner before forwarding an owner's operation, so a
 * mutation that refuses here is reporting a broken gate, not a decision the
 * person can revisit by editing a form.
 *
 * It also keeps the wiring honest: the admin functions return many different
 * shapes, and threading a refusal through each would mean changing every one
 * of their return types and every component that reads them. A throw sits in
 * one middleware ahead of them all, and it fails closed — an exception is a
 * 500, never a silent success.
 */
export async function assertAdmin(): Promise<string> {
  const decision = await requireAdmin()
  if (!decision.ok) throw new Error(decision.reason)
  return decision.value
}

// ── The one door for a caller that is not a person ─────────────────────────
//
// Everything above answers "which signed-in human is this, and are they an
// admin". A machine caller has no such caller and no session, so
// `assertAdmin()` would read an absent identity as a refusal.
//
// The answer is NOT to weaken `assertAdmin`. A bypass flag on the human gate
// is how a gate stops meaning anything. So the machine caller gets its own
// named function, which can be grepped, reviewed and counted — there are
// exactly as many machine-authorised call sites as there are references to
// this symbol. Its job is to refuse a proof that does not actually say so, and
// to name the actor the write will be recorded under.

/**
 * What a verified machine caller hands in. A nominal-ish shape rather than a
 * bare string, so `assertMachineActor(someUserInput)` does not typecheck.
 */
export type MachineProof = {
  /** Which machine door this came through. Each has its own review, below. */
  door: 'node-token'
  /** The node the token belongs to, as host/node-tokens.ts identified it. */
  node: { id: string; name: string }
  /** The node row's state when the token was checked. Only `approved` may write. */
  state: string
}

// THE DOOR: a node's API token (`/api/v1`, the native app). (The other,
// /mcp's scoped token, went to the controller with the MCP tools in 6.9.5.)
//
// What authorises it: a 256-bit bearer value matched
// against a stored digest before any work (host/node-tokens.ts). What differs
// is where it comes from and what bounds it. Nobody mints one by hand: it is
// born in a pairing, which an admin starts on Settings › Machines and which
// approves the node under that admin's name — so every such token traces to
// one admin's decision about one device, shown on that page, and ends with it
// (revoke, forget and the device's own leave delete it). There is no read
// scope to check: the app's reads and writes are one grant, the operator's own
// phone standing in for the operator. So the thing this function refuses is a
// token whose node is not `approved` — checked by the caller on every request,
// and again here, because this is the line a write crosses.
//
// The writes it reaches are the routes of host/api/v1/ and no others: each
// calls the flow a button calls, with its guards and ceremonies, and the
// actor below goes on the record.

/**
 * The actor a token-authenticated mutation may proceed with, or a throw.
 *
 * Mirrors `assertAdmin()`'s contract deliberately — same return type, same
 * failure mode, so a write flow reads identically whichever door reached it —
 * and shares none of its mechanism, because there is no person for the
 * controller to name.
 */
export function assertMachineActor(proof: MachineProof): string {
  if (proof.door !== 'node-token') throw new Error('unknown machine door')
  if (proof.state !== 'approved')
    throw new Error('this device is not approved, so nothing was done')
  const name = proof.node.name.trim()
  if (name === '' || proof.node.id === '') {
    throw new Error('the token named no device to record the write under')
  }
  // Namespaced, always: a record that says `node:x` says which door it came
  // through, which is the fact an audit actually wants.
  return `node:${name}`
}
