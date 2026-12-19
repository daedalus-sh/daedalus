import type { McpServer } from '@modelcontextprotocol/sdk/server/mcp.js'
import { WebStandardStreamableHTTPServerTransport } from '@modelcontextprotocol/sdk/server/webStandardStreamableHttp.js'
import { confirmation, diagnosticResponse, principal } from '../diagnostics'
import { identifyMcpToken, type McpIdentity, stampMcpTokenUse } from './tokens'

// The door: HTTP in, MCP out.
//
// ── the posture ────────────────────────────────────────────────────────────
//
// /mcp is in daedalus's `authBypassRule` (nix/stacks/daedalus/daedalus.nix), so a
// request arrives here WITHOUT passing Pocket ID — an agent cannot hold a
// passkey. Three things make that acceptable, and all
// three have to stay true:
//
//   1. The endpoint is LAN-only. daedalus is `stage = "lab"`: no Cloudflare
//      tunnel route, no public CNAME. The only callers are on this network.
//   2. `isolated = true` puts the container on a private bridge whose only
//      other member is traefik, so nothing on traefik-net can dial it past
//      the gate. (It also sits on app-db and monitoring for its own reads;
//      those bridges' members are the only other containers that can reach it.)
//   3. THIS FILE. A scoped token, hashed, compared in constant time, checked
//      BEFORE any work — no body parse, no database read beyond the token
//      lookup, no tool registration. Fail-closed: no token, unknown token,
//      revoked token and malformed header all answer 401 and do nothing.
//
// The token IS the authentication on this path. It is also the AUTHORIZATION for the writes, which is why
// core/authz.ts has one named function for a machine caller
// (`assertMachineActor`, called from server.ts) rather than a flag on the
// human gate.
//
// ── stateless ─────────────────────────────────────────────────────────────
//
// A fresh transport and a fresh server per request, `sessionIdGenerator:
// undefined`. No session table, nothing to leak between callers, and no
// resumption story to get wrong; the caller's scope is closed over by that
// one request's handlers and cannot outlive it. POST only — a stateless
// server has no server-initiated notifications to stream, so GET and DELETE
// answer 405, which the Streamable HTTP spec provides for.

const BEARER = /^Bearer\s+(.+)$/i

/** What the caller proved, or the response to send instead. `delegated`: the
 * controller proved it (wave 6.9.4), and Node never stamps it. */
type Gate =
  | { ok: true; identity: McpIdentity; delegated: boolean }
  | { ok: false; response: Response }

// Once the controller's store holds the tokens (wave 6.9.4) it authenticates
// every /mcp call itself and, for a tool still served here, sends the identity
// it proved instead of the bearer: base64url JSON `{id,label,scope}`. Only on
// the controller's private socket; anywhere else, or beside a bearer, it is
// refused. Node then neither reads nor writes the token table.
const DELEGATE = 'x-controller-mcp-delegate'
const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/

async function delegated(request: Request, value: string): Promise<Gate> {
  const bad = { ok: false as const, response: jsonRpcError(400, -32600, 'bad request') }
  const { onControllerSocket } = await import('../../core/bridge')
  if (!onControllerSocket() || request.headers.has('authorization') || value.length > 1024) {
    return bad
  }
  let doc: unknown
  try {
    doc = JSON.parse(Buffer.from(value, 'base64url').toString('utf8'))
  } catch {
    return bad
  }
  if (typeof doc !== 'object' || doc === null) return bad
  const { id, label, scope } = doc as Record<string, unknown>
  if (
    typeof id !== 'string' ||
    !(id === 'gateway' || UUID.test(id)) ||
    typeof label !== 'string' ||
    label.trim() === '' ||
    (scope !== 'read' && scope !== 'write')
  ) {
    return bad
  }
  return { ok: true, identity: { id, label, scope }, delegated: true }
}

const jsonRpcError = (status: number, code: number, message: string): Response =>
  new Response(JSON.stringify({ jsonrpc: '2.0', id: null, error: { code, message } }), {
    status,
    headers: {
      'content-type': 'application/json',
      // Tells a client that DOES know how to authenticate which scheme to use.
      ...(status === 401 ? { 'www-authenticate': 'Bearer realm="daedalus"' } : {}),
    },
  })

/**
 * Who is calling, from `Authorization: Bearer <token>` and nothing else.
 *
 * One header, one scheme. A query parameter would put the credential in every
 * proxy log on the path, and a second accepted header would be a second thing
 * to get wrong.
 */
async function authenticate(request: Request): Promise<Gate> {
  const delegate = request.headers.get(DELEGATE)
  if (delegate !== null) return delegated(request, delegate)
  const header = request.headers.get('authorization') ?? ''
  const token = BEARER.exec(header)?.[1] ?? null

  const identity = await identifyMcpToken(token)
  if (identity === null) {
    // Deliberately one sentence for every failure. Saying WHICH failure it was
    // tells a caller whether a guessed token exists.
    return { ok: false, response: jsonRpcError(401, -32001, 'bad or missing MCP token') }
  }
  return { ok: true, identity, delegated: false }
}

/** Builds the server one request talks to, for the caller the gate let in. */
export type McpServerBuilder = (identity: McpIdentity) => McpServer | Promise<McpServer>

/**
 * Handle one MCP request. Exported for the routes and for the test. `build`
 * chooses the server: the control plane's own by default, League's for
 * /mcp/league (host/mcp/league.ts), Age of Empires' for /mcp/aoe (host/mcp/aoe.ts) — the door and the token are the same.
 */
export async function handleMcpRequest(
  request: Request,
  build?: McpServerBuilder,
): Promise<Response> {
  if (request.method !== 'POST') {
    return new Response(
      JSON.stringify({
        jsonrpc: '2.0',
        id: null,
        error: { code: -32000, message: 'this MCP server is stateless: POST only' },
      }),
      { status: 405, headers: { 'content-type': 'application/json', allow: 'POST' } },
    )
  }

  const gate = await authenticate(request)
  if (!gate.ok) return gate.response

  const actor = principal('mcp', gate.identity.id, gate.identity.scope)
  if (!build) {
    const check = confirmation(request, actor)
    if (check) return check
  }

  // The controller answers this request itself (a tool's `mcp.<tool>` row in
  // site/dispatch.json is `rust`, waves 6.9.2–6.9.3) and asks only for the
  // verdict: the token gate above ran as it always does, and a caller it let
  // in is answered 204, echoing the nonce and naming the token's scope, with
  // no server built and no tool run. Only the controller sets this header,
  // and only on its private socket; anywhere else it is refused.
  const authorizeOnly = request.headers.get('x-controller-authorize-only')
  if (authorizeOnly !== null) {
    const { onControllerSocket } = await import('../../core/bridge')
    if (gate.delegated || !onControllerSocket() || !/^[0-9a-f]{32}$/.test(authorizeOnly)) {
      return jsonRpcError(400, -32600, 'bad request')
    }
    void stampMcpTokenUse(gate.identity.id)
    // A write token also names whom a write the controller runs is recorded
    // under: the actor server.ts's `authoriseWrite` gives the same token.
    const headers: Record<string, string> = {
      'x-controller-authorize-only': authorizeOnly,
      'x-mcp-scope': gate.identity.scope,
    }
    if (gate.identity.scope === 'write') {
      const { assertMachineActor } = await import('../../core/authz')
      headers['x-controller-actor'] = encodeURIComponent(
        assertMachineActor({ door: 'mcp-token', label: gate.identity.label, scope: 'write' }),
      )
    }
    return new Response(null, { status: 204, headers })
  }

  // After the gate, never before: a stamp is a write, and an unauthenticated
  // caller must not be able to make this endpoint write anything at all. Not
  // awaited — the timestamp is an audit convenience and must not add a round
  // trip to every tool call, nor fail one. A delegated call was stamped where
  // it was proved.
  if (!gate.delegated) void stampMcpTokenUse(gate.identity.id)

  const server = await (build ?? (await import('./server')).buildMcpServer)(gate.identity)
  const transport = new WebStandardStreamableHTTPServerTransport({
    // Stateless: no session id, no session validation, nothing held between
    // requests.
    sessionIdGenerator: undefined,
    // Answer with a plain JSON body rather than opening an SSE stream. Nothing
    // here is long-running from the transport's point of view — a write tool
    // returns as soon as the host's run has started, and the host's
    // progress is read back by a later read-tool call (builds.get,
    // deployments, apply.preview's `blocked`), not by streaming.
    enableJsonResponse: true,
  })

  await server.connect(transport)
  try {
    const run = () => transport.handleRequest(request)
    return await (build ? run() : diagnosticResponse(request, actor, run))
  } finally {
    // The JSON response is fully buffered by the time handleRequest resolves
    // (enableJsonResponse), so closing here cannot truncate it — and leaving
    // one open per request would leak a server object per call.
    await server.close().catch(() => undefined)
  }
}
