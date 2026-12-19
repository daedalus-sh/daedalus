import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { runOnControllerSocket } from '../../core/bridge'
import { MCP_TOOLS } from '../../lib/mcp'

// The door in front of daedalus's tools.
//
// /mcp is one of the paths outside the Pocket ID gate (authBypassRule in
// nix/stacks/daedalus/daedalus.nix), because an agent cannot hold a passkey. It
// carries a scoped token instead — and a write token can start a build, move an
// image pin and press Apply, which is the widest thing any credential on this
// box does. So the gate is tested for what it does, not what it answers:
//
// EVERY ASSERTION HERE IS ABOUT THE SIDE EFFECT, not the status code. A 401
// that still ran the tool would pass a status-only test and would already have
// queued the build by the time the caller read the body.
//
// Three properties, each of which is invisible from the outside when it breaks:
//
//   1. no token, wrong token, revoked token → 401, and NOTHING happened: no
//      server built, no tool run, not even a lastUsedAt write.
//   2. a read token cannot reach a write tool. The refusal is a tool error, and
//      the underlying flow was never called.
//   3. a write tool's actor is the TOKEN'S LABEL, namespaced `mcp:`. A write
//      attributed to "unknown operator" is a write nobody can trace.

const h = vi.hoisted(() => ({
  /** What identifyMcpToken will answer, keyed by the presented token. */
  tokens: new Map<string, { id: string; label: string; scope: 'read' | 'write' }>(),
  stamps: [] as string[],
  builds: [] as { app: string; actor: string }[],
  cancels: [] as { app: string; id: string; actor: string }[],
  healthReads: 0,
  taught: [] as unknown[][],
}))

vi.mock('../../core/aoe/catalogue', () => ({
  teach: async (...args: unknown[]) => {
    h.taught.push(args)
  },
}))

vi.mock('./tokens', () => ({
  identifyMcpToken: async (presented: string | null) =>
    presented === null ? null : (h.tokens.get(presented) ?? null),
  stampMcpTokenUse: async (id: string) => {
    h.stamps.push(id)
  },
}))

vi.mock('../../core/builds/actions', () => ({
  buildNow: async (input: { app: string; actor: string }) => {
    h.builds.push(input)
    return { ok: true, value: { id: 'build-1', sha: 'a'.repeat(40), existing: false } }
  },
  cancelBuild: async (_ctx: unknown, input: { app: string; id: string; actor: string }) => {
    h.cancels.push(input)
    return { ok: true, value: null }
  },
}))

vi.mock('../../core/ctx', () => ({ makeCtx: async () => ({}) }))

vi.mock('../../lib/dashboard/health', () => ({
  loadHealth: async () => {
    h.healthReads++
    return { probes: [{ name: 'daedalus', healthy: true }], failing: [], unavailable: false }
  },
}))

const READ_TOKEN = 'dmcp_read-token-value'
const WRITE_TOKEN = 'dmcp_write-token-value'

beforeEach(() => {
  h.tokens = new Map([
    [READ_TOKEN, { id: 'tok-read', label: 'triage', scope: 'read' as const }],
    [WRITE_TOKEN, { id: 'tok-write', label: 'claude-code', scope: 'write' as const }],
  ])
  h.stamps = []
  h.builds = []
  h.cancels = []
  h.healthReads = 0
  h.taught = []
})

afterEach(() => {
  vi.clearAllMocks()
})

type RpcBody = {
  jsonrpc: '2.0'
  id?: number
  method: string
  params?: Record<string, unknown>
}

async function call(body: RpcBody, token?: string, method = 'POST') {
  const { handleMcpRequest } = await import('./http')
  return handleMcpRequest(
    new Request('http://app-daedalus:3000/mcp', {
      method,
      headers: {
        'content-type': 'application/json',
        accept: 'application/json, text/event-stream',
        ...(token === undefined ? {} : { authorization: `Bearer ${token}` }),
      },
      ...(method === 'POST' ? { body: JSON.stringify(body) } : {}),
    }),
  )
}

const INITIALIZE: RpcBody = {
  jsonrpc: '2.0',
  id: 1,
  method: 'initialize',
  params: {
    protocolVersion: '2025-06-18',
    capabilities: {},
    clientInfo: { name: 'vitest', version: '1' },
  },
}

const callTool = (name: string, args: Record<string, unknown> = {}): RpcBody => ({
  jsonrpc: '2.0',
  id: 2,
  method: 'tools/call',
  params: { name, arguments: args },
})

/** The one text block a tool answers with, parsed back out of the envelope. */
function toolText(payload: unknown): { text: string; isError: boolean } {
  const result = (payload as { result?: { content?: { text?: string }[]; isError?: boolean } })
    .result
  return { text: result?.content?.[0]?.text ?? '', isError: result?.isError === true }
}

describe('a request with a token that does not match', () => {
  it('answers 401 and does nothing at all', async () => {
    // A missing header, a blank one, a wrong token, and — because the match
    // must be on the whole string — a correct prefix and one character more.
    for (const token of [undefined, '', 'wrong', WRITE_TOKEN.slice(0, -1), `${WRITE_TOKEN}x`]) {
      const res = await call(callTool('build.now', { app: 'anansi' }), token)
      expect(res.status, String(token)).toBe(401)
      expect(await res.json()).toMatchObject({
        error: { code: -32001, message: 'bad or missing MCP token' },
      })
    }
    // The point of the test: not one of those reached a tool, and not one of
    // them even got this endpoint to write a timestamp.
    expect(h.builds).toEqual([])
    expect(h.stamps).toEqual([])
  })

  it('names the scheme, so a client that can authenticate knows how', async () => {
    const res = await call(INITIALIZE)
    expect(res.headers.get('www-authenticate')).toBe('Bearer realm="daedalus"')
  })

  it('refuses a revoked token exactly as it refuses an unknown one', async () => {
    // Revocation is `identifyMcpToken` answering null — the same answer an
    // unknown token gets, deliberately, so a caller cannot learn that a token
    // it guessed once existed.
    h.tokens.delete(WRITE_TOKEN)
    const res = await call(callTool('build.now', { app: 'anansi' }), WRITE_TOKEN)
    expect(res.status).toBe(401)
    expect(h.builds).toEqual([])
  })

  it('refuses before reading the body, so a malformed request is still a 401', async () => {
    const { handleMcpRequest } = await import('./http')
    const res = await handleMcpRequest(
      new Request('http://app-daedalus:3000/mcp', {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: 'not json at all',
      }),
    )
    expect(res.status).toBe(401)
    expect(h.stamps).toEqual([])
  })
})

describe('a GET', () => {
  it('is refused: this server is stateless, so there is no stream to open', async () => {
    const res = await call(INITIALIZE, WRITE_TOKEN, 'GET')
    expect(res.status).toBe(405)
    expect(res.headers.get('allow')).toBe('POST')
    expect(h.stamps).toEqual([])
  })
})

describe('the catalogue', () => {
  it('offers every tool in MCP_TOOLS, whatever the token can reach', async () => {
    // Registered for both scopes on purpose: a read token can SEE what a write
    // token would reach, and the refusal happens at the call rather than being
    // hidden inside "unknown tool".
    for (const token of [READ_TOKEN, WRITE_TOKEN]) {
      await call(INITIALIZE, token)
      const res = await call({ jsonrpc: '2.0', id: 3, method: 'tools/list' }, token)
      expect(res.status).toBe(200)
      const body = (await res.json()) as { result: { tools: { name: string }[] } }
      expect(body.result.tools.map((t) => t.name).sort()).toEqual(
        MCP_TOOLS.map((t) => t.name).sort(),
      )
    }
  })

  it('offers both design documents as resources', async () => {
    await call(INITIALIZE, READ_TOKEN)
    const res = await call({ jsonrpc: '2.0', id: 4, method: 'resources/list' }, READ_TOKEN)
    const body = (await res.json()) as { result: { resources: { uri: string }[] } }
    expect(body.result.resources.map((r) => r.uri).sort()).toEqual([
      'daedalus://docs/architecture',
      'daedalus://docs/builds',
    ])
  })
})

describe('a read token', () => {
  it('reaches a read tool', async () => {
    const res = await call(callTool('health'), READ_TOKEN)
    expect(res.status).toBe(200)
    const { text, isError } = toolText(await res.json())
    expect(isError).toBe(false)
    expect(JSON.parse(text)).toMatchObject({ failing: [], unavailable: false })
    expect(h.healthReads).toBe(1)
    // The call was stamped, so an unused token is visible enough to revoke.
    expect(h.stamps).toEqual(['tok-read'])
  })

  it('cannot reach a write tool, and the flow behind it is never called', async () => {
    for (const [name, args] of [
      ['build.now', { app: 'anansi' }],
      ['build.cancel', { app: 'anansi', id: 'build-1' }],
      ['apply', {}],
      ['apply.discard', {}],
    ] as const) {
      const res = await call(callTool(name, args), READ_TOKEN)
      // A refusal, not a transport error: the caller asked a real question and
      // gets a real sentence back.
      expect(res.status, name).toBe(200)
      const { text, isError } = toolText(await res.json())
      expect(isError, name).toBe(true)
      expect(text).toContain('read-only')
      expect(text).toContain(name)
    }
    expect(h.builds).toEqual([])
    expect(h.cancels).toEqual([])
  })
})

describe('a write token', () => {
  it("threads the token's LABEL through as the actor, namespaced", async () => {
    const res = await call(callTool('build.now', { app: 'anansi' }), WRITE_TOKEN)
    expect(res.status).toBe(200)
    expect(toolText(await res.json()).isError).toBe(false)
    // Not "unknown operator", and not the bare label either: `mcp:` says which
    // door the write came through, which is what an audit of a build row or a
    // site commit actually wants to know.
    expect(h.builds).toEqual([{ app: 'anansi', actor: 'mcp:claude-code' }])
  })

  it('threads it through cancel too', async () => {
    await call(callTool('build.cancel', { app: 'anansi', id: 'build-1' }), WRITE_TOKEN)
    expect(h.cancels).toEqual([{ app: 'anansi', id: 'build-1', actor: 'mcp:claude-code' }])
  })

  it('still reaches every read tool', async () => {
    const res = await call(callTool('health'), WRITE_TOKEN)
    expect(toolText(await res.json()).isError).toBe(false)
    expect(h.healthReads).toBe(1)
  })
})

it('serializes the three tools/list contracts', async () => {
  const { handleMcpRequest } = await import('./http')
  const { buildAoeServer } = await import('./aoe')
  const { buildLeagueServer } = await import('./league')
  const { existsSync, readFileSync } = await import('node:fs')
  const { fileURLToPath } = await import('node:url')
  const result: Record<string, unknown> = {}
  for (const [path, build] of [
    ['/mcp', undefined],
    ['/mcp/aoe', buildAoeServer],
    ['/mcp/league', buildLeagueServer],
  ] as const) {
    const reply = await handleMcpRequest(
      new Request(`http://app-daedalus:3000${path}`, {
        method: 'POST',
        headers: {
          'content-type': 'application/json',
          accept: 'application/json, text/event-stream',
          authorization: `Bearer ${READ_TOKEN}`,
        },
        body: JSON.stringify({ jsonrpc: '2.0', id: 5, method: 'tools/list' }),
      }),
      build,
    )
    expect(reply.status).toBe(200)
    result[path] = ((await reply.json()) as { result: { tools: unknown[] } }).result.tools
  }
  const path = 'agent/controller-core/catalog/mcp-tools.json'
  const fixture = [
    fileURLToPath(new URL(`../../../../${path}`, import.meta.url)),
    `/engine/${path}`,
  ].find((p) => existsSync(p))
  if (fixture === undefined) throw new Error('missing Rust tool contract')
  expect(JSON.stringify(result)).toBe(readFileSync(fixture, 'utf8').trim())
})

it('explains invalid search bounds without logging or echoing user input', async () => {
  for (const [container, text, expected] of [
    ['test', 'x'.repeat(201), '200 characters'],
    ['test', 'x\0y', 'no NUL'],
    ['invalid/target', '', 'Invalid container name'],
  ] as const) {
    const r = await call(callTool('logs.search', { container, text }), READ_TOKEN)
    const result = toolText(await r.json())
    expect(result.isError).toBe(true)
    expect(result.text).toContain(expected)
    expect(result.text).not.toContain(container)
  }
})

it('isolates concurrent MCP grants and checks the same scope again without executing a second tool', async () => {
  const { handleMcpRequest } = await import('./http')
  const raw = (n: string, confirm = false) =>
    handleMcpRequest(
      new Request('http://app-daedalus:3000/mcp', {
        method: 'POST',
        headers: {
          authorization: `Bearer ${READ_TOKEN}`,
          'content-type': 'application/json',
          accept: 'application/json, text/event-stream',
          [confirm ? 'x-controller-log-confirm' : 'x-controller-log-challenge']: confirm
            ? n
            : `se-${n}`,
        },
        body: confirm
          ? undefined
          : JSON.stringify(callTool('logs.search', { container: 'test', text: n })),
      }),
    )
  const run = (n: string, confirm = false) => runOnControllerSocket(() => raw(n, confirm))
  const nonces = ['1'.repeat(32), '2'.repeat(32)]
  const tcp = await raw('0'.repeat(32))
  expect(tcp.headers.has('x-controller-log-grant')).toBe(false)
  expect(h.stamps.splice(0)).toEqual(['tok-read'])
  await Promise.all(
    nonces.map(async (nonce) => {
      const r = await run(nonce)
      const payload = await r.json()
      expect(toolText(payload).isError).toBe(false)
      expect(JSON.parse(toolText(payload).text)).toMatchObject({ content: null })
      const g = JSON.parse(
        Buffer.from(r.headers.get('x-controller-log-grant') ?? '', 'base64url').toString(),
      )
      expect(g).toMatchObject({
        nonce,
        input: { op: 'logs.search', container: 'test', text: nonce },
      })
      expect((await run(nonce, true)).headers.get('x-controller-log-grant')).toBe(
        `${nonce}.${g.actor}`,
      )
    }),
  )
  h.tokens.clear()
  expect((await run('1'.repeat(32), true)).status).toBe(401)
  expect(h.stamps.length).toBe(2)
})

describe('the controller answering a tool itself (waves 6.9.2–6.9.3)', () => {
  const NONCE = 'a'.repeat(32)
  const asked = (token: string | undefined, nonce = NONCE) =>
    import('./http').then(({ handleMcpRequest }) =>
      handleMcpRequest(
        new Request('http://app-daedalus:3000/mcp', {
          method: 'POST',
          headers: {
            'content-type': 'application/json',
            accept: 'application/json, text/event-stream',
            'x-controller-authorize-only': nonce,
            ...(token === undefined ? {} : { authorization: `Bearer ${token}` }),
          },
          body: JSON.stringify(callTool('build.now', { app: 'iris' })),
        }),
      ),
    )

  it('answers 204 with the nonce and the scope, and runs nothing', async () => {
    for (const [token, scope] of [
      [READ_TOKEN, 'read'],
      [WRITE_TOKEN, 'write'],
    ] as const) {
      const res = await runOnControllerSocket(() => asked(token))
      expect(res.status).toBe(204)
      expect(res.headers.get('x-controller-authorize-only')).toBe(NONCE)
      expect(res.headers.get('x-mcp-scope')).toBe(scope)
      // Only a write grant names the actor a controller-run write records.
      expect(res.headers.has('x-controller-actor')).toBe(scope === 'write')
    }
    expect(h.builds).toEqual([])
    expect(h.stamps).toEqual(['tok-read', 'tok-write'])
  })

  it('refuses a bad token as it always does, before the nonce', async () => {
    const res = await runOnControllerSocket(() => asked('dmcp_wrong'))
    expect(res.status).toBe(401)
    expect(res.headers.has('x-mcp-scope')).toBe(false)
    expect(h.stamps).toEqual([])
  })

  it('refuses the header off the controller socket, or malformed', async () => {
    expect((await asked(WRITE_TOKEN)).status).toBe(400)
    expect((await runOnControllerSocket(() => asked(WRITE_TOKEN, 'nonce'))).status).toBe(400)
    expect(h.builds).toEqual([])
    expect(h.stamps).toEqual([])
  })
})

describe('a token the controller proved (wave 6.9.4)', () => {
  const delegate = (doc: unknown) => Buffer.from(JSON.stringify(doc)).toString('base64url')
  const sent = (value: string, extra: Record<string, string> = {}) =>
    import('./http').then(({ handleMcpRequest }) =>
      handleMcpRequest(
        new Request('http://app-daedalus:3000/mcp', {
          method: 'POST',
          headers: {
            'content-type': 'application/json',
            accept: 'application/json, text/event-stream',
            'x-controller-mcp-delegate': value,
            ...extra,
          },
          body: JSON.stringify(callTool('build.now', { app: 'iris' })),
        }),
      ),
    )
  const WRITE = delegate({
    id: '00000000-0000-4000-8000-000000000001',
    label: 'claude',
    scope: 'write',
  })

  it('runs the tool as the proved token, never reading or stamping the table', async () => {
    const res = await runOnControllerSocket(() => sent(WRITE))
    expect(res.status).toBe(200)
    expect(toolText(await res.json()).isError).toBe(false)
    expect(h.builds).toEqual([{ app: 'iris', actor: 'mcp:claude' }])
    expect(h.stamps).toEqual([])
  })

  it('keeps a proved read token read-only', async () => {
    const read = delegate({ id: 'gateway', label: 'gateway', scope: 'read' })
    const res = await runOnControllerSocket(() => sent(read))
    expect(toolText(await res.json()).isError).toBe(true)
    expect(h.builds).toEqual([])
  })

  it('refuses the header off the socket, beside a bearer, malformed, or with authorize-only', async () => {
    expect((await sent(WRITE)).status).toBe(400)
    for (const [value, extra] of [
      [WRITE, { authorization: `Bearer ${WRITE_TOKEN}` }],
      ['not base64 json', {}],
      [delegate({ id: 'tok', label: 'x', scope: 'write' }), {}],
      [delegate({ id: 'gateway', label: ' ', scope: 'write' }), {}],
      [delegate({ id: 'gateway', label: 'x', scope: 'admin' }), {}],
      [WRITE, { 'x-controller-authorize-only': 'a'.repeat(32) }],
    ] as const) {
      const res = await runOnControllerSocket(() => sent(value, extra))
      expect(res.status).toBe(400)
    }
    expect(h.builds).toEqual([])
    expect(h.stamps).toEqual([])
  })
})

describe('aoe.name, the one write on /mcp/aoe', () => {
  const name = async (token: string) => {
    const { handleMcpRequest } = await import('./http')
    const { buildAoeServer } = await import('./aoe')
    const res = await handleMcpRequest(
      new Request('http://app-daedalus:3000/mcp/aoe', {
        method: 'POST',
        headers: {
          'content-type': 'application/json',
          accept: 'application/json, text/event-stream',
          authorization: `Bearer ${token}`,
        },
        body: JSON.stringify(callTool('aoe.name', { kind: 'tech', id: 906, name: 'Thing' })),
      }),
      buildAoeServer,
    )
    return toolText(await res.json())
  }

  it('refuses a read token before saving anything', async () => {
    expect(await name(READ_TOKEN)).toEqual({
      text: 'aoe.name needs a write token; this token is read-only, so nothing was done.',
      isError: true,
    })
    expect(h.taught).toEqual([])
  })

  it('saves with a write token', async () => {
    expect(await name(WRITE_TOKEN)).toEqual({
      text: JSON.stringify({ saved: { 'tech 906': 'Thing' } }),
      isError: false,
    })
    expect(h.taught).toEqual([['tech', 906, 'Thing']])
  })
})
