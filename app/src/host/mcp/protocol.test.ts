import { existsSync, readFileSync, writeFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { expect, it, vi } from 'vitest'

// The protocol half of the MCP door, as the SDK answers it, recorded for the
// controller (agent/src/service/web/mcp.rs, waves 6.9.2 and 6.9.3): every
// reply that does not depend on a tool's data — initialize and its version
// negotiation, ping, tools/list, resources/list, a notification, an unknown
// method or tool, and the transport's own refusals — for each of the three
// endpoints, after the token gate let the caller in. The Rust door answers
// the same requests byte for byte (its test replays this file), so a client
// cannot tell which side spoke. A request this file does not cover is one
// the controller hands to the app unchanged.
//
// MCP_PROTOCOL_FIXTURE=write regenerates the file; otherwise it must match.

vi.mock('./tokens', () => ({
  identifyMcpToken: async (presented: string | null) =>
    presented === 'dmcp_fixture' ? { id: 'tok', label: 'fixture', scope: 'read' } : null,
  stampMcpTokenUse: async () => undefined,
}))

type Case = {
  path: string
  headers: Record<string, string>
  body: string
}
type Reply = { status: number; headers: Record<string, string>; body: string }

const BASE = {
  'content-type': 'application/json',
  accept: 'application/json, text/event-stream',
}

const init = (version: string, id: unknown = 1) =>
  JSON.stringify({
    jsonrpc: '2.0',
    id,
    method: 'initialize',
    params: { protocolVersion: version, capabilities: {}, clientInfo: { name: 'c', version: '1' } },
  })

function cases(path: string): Case[] {
  const c = (body: string, headers: Record<string, string> = {}): Case => ({
    path,
    headers: { ...BASE, ...headers },
    body,
  })
  const v = { 'mcp-protocol-version': '2025-06-18' }
  return [
    c(init('2025-06-18')),
    c(init('2025-11-25', 'one')),
    c(init('2024-11-05', 0)),
    c(init('1999-01-01', 9)),
    c(JSON.stringify({ jsonrpc: '2.0', method: 'notifications/initialized' }), v),
    c(JSON.stringify({ jsonrpc: '2.0', id: 7, method: 'ping' }), v),
    c(JSON.stringify({ jsonrpc: '2.0', id: 3, method: 'tools/list' }), v),
    c(JSON.stringify({ jsonrpc: '2.0', id: 'x', method: 'tools/list', params: {} })),
    c(JSON.stringify({ jsonrpc: '2.0', id: 4, method: 'tools/list' }), {
      'mcp-protocol-version': '2099-01-01',
    }),
    c(JSON.stringify({ jsonrpc: '2.0', id: 5, method: 'resources/list' }), v),
    c(JSON.stringify({ jsonrpc: '2.0', id: 6, method: 'prompts/list' }), v),
    c(JSON.stringify({ jsonrpc: '2.0', id: 8, method: 'no/such' }), v),
    c(
      JSON.stringify({
        jsonrpc: '2.0',
        id: 10,
        method: 'tools/call',
        params: { name: 'no.such', arguments: {} },
      }),
      v,
    ),
    c(JSON.stringify({ jsonrpc: '2.0', id: 11, method: 'tools/list' }), {
      accept: 'application/json',
    }),
    c(JSON.stringify({ jsonrpc: '2.0', id: 12, method: 'tools/list' }), {
      'content-type': 'text/plain',
    }),
    c('{not json'),
    c(JSON.stringify({ id: 13, method: 'tools/list' })),
  ]
}

async function answer(k: Case): Promise<Reply> {
  const { handleMcpRequest } = await import('./http')
  const builders: Record<string, (() => Promise<unknown>) | undefined> = {
    '/mcp': undefined,
    '/mcp/league': async () => (await import('./league')).buildLeagueServer,
    '/mcp/aoe': async () => (await import('./aoe')).buildAoeServer,
  }
  const pick = builders[k.path]
  const build = pick === undefined ? undefined : await pick()
  const res = await handleMcpRequest(
    new Request(`http://app-daedalus:3000${k.path}`, {
      method: 'POST',
      headers: { ...k.headers, authorization: 'Bearer dmcp_fixture' },
      body: k.body,
    }),
    build as never,
  )
  const headers: Record<string, string> = {}
  for (const name of ['content-type', 'allow', 'mcp-session-id']) {
    const value = res.headers.get(name)
    if (value !== null) headers[name] = value
  }
  return { status: res.status, headers, body: await res.text() }
}

it('records the protocol the controller answers in its place', async () => {
  const out: { request: Case; reply: Reply }[] = []
  for (const path of ['/mcp/league', '/mcp/aoe', '/mcp']) {
    for (const request of cases(path)) out.push({ request, reply: await answer(request) })
  }
  const text = `${JSON.stringify(out, null, 1)}\n`
  const rel = 'agent/src/service/web/mcp/protocol.json'
  const target = [
    fileURLToPath(new URL(`../../../../${rel}`, import.meta.url)),
    `/engine/${rel}`,
  ].find((p) => existsSync(p))
  if (process.env.MCP_PROTOCOL_FIXTURE === 'write') {
    writeFileSync(fileURLToPath(new URL(`../../../../${rel}`, import.meta.url)), text)
    return
  }
  if (target === undefined) throw new Error('missing the controller protocol fixture')
  expect(text).toBe(readFileSync(target, 'utf8'))
})
