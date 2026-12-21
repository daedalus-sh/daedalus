import { existsSync, readFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { runOnControllerSocket } from '../../../core/bridge'
import type { Ctx } from '../../../core/ctx'
import { ControllerError } from '../../controller/wire'
import type { NodeIdentity } from '../../node-tokens'
import { type ApiDeps, handleApiV1, matchRoute, ROUTES, TARGETS, targetOf } from './handle'

// The phone routes the controller answers (wave 6.9.6, agent
// src/service/web/phone.rs) against this handler: each case in the shared
// fixtures runs here with the same values its shared operations answer, and
// its status and bytes must be the fixture's, which the Rust adapter's test
// holds too. The door's own refusals (a revoked token, a bad query, a header
// anywhere but the controller's socket) are this side's alone: the
// controller passes them through as sent.

type Case = {
  name: string
  method: 'GET' | 'POST'
  path: string
  query: string
  body?: unknown
  sources: {
    tools?: Record<string, unknown>
    ops?: Record<string, unknown>
    pending?: unknown
    queue?: unknown
    moving?: string
    hostname?: string
    engineRev?: string | null
    /** The controller's own calls: a value, or `{ $error: { code, message } }`. */
    api?: Record<string, unknown>
    /** System › Host and Memory as their loaders answer. */
    host?: unknown
    memory?: unknown
    /** A node's processor history by id. */
    cpu?: Record<string, number[]>
    /** Claude Code's release gap by installed version (`null` for none): the
     *  controller's feed fill (`api.claude.feeds`); the app reads none (6.2.4). */
    gaps?: Record<string, unknown>
    /** `Date.now()` for the case. */
    now?: number
    /** A write's flow: the input it must be handed, and how it ends (a value,
     *  `{ $refused: { code, reason } }`, `{ $threw }` or `{ $controller: { code, message } }`). */
    flows?: Record<string, { input: unknown; answer: unknown }>
    /** `pendingApply`: its value, or `{ $error: { code, message } }`; none is no answer. */
    applyBar?: unknown
    /** `loadAlerts`' counts, and `errorSummary`'s content. */
    alerts?: unknown
    errors?: unknown
  }
  writes?: number
  expect: { status: number; body: unknown }
}
type Fixtures = {
  node: { id: string; name: string; os: string }
  machines: { node: { id: string; name: string; os: string; state: string } }[]
  cases: Case[]
}

function enginePath(path: string): string {
  const found = [
    fileURLToPath(new URL(`../../../../../${path}`, import.meta.url)),
    `/engine/${path}`,
  ].find((p) => existsSync(p))
  if (found === undefined) throw new Error(`missing ${path}`)
  return found
}
const FX = JSON.parse(
  readFileSync(enginePath('agent/src/service/web/phone/fixtures.json'), 'utf8'),
) as Fixtures
const PHONE = JSON.parse(
  readFileSync(enginePath('agent/controller-core/catalog/phone.json'), 'utf8'),
) as [string, string, string, string][]

const h = vi.hoisted(() => ({
  sources: {} as Case['sources'],
  machines: [] as Fixtures['machines'],
  writes: 0,
  touched: 0,
}))

/** A source value, or the reader's failure the fixture names. */
function value(kind: 'tools' | 'ops', name: string): unknown {
  h.touched++
  const table = h.sources[kind] ?? {}
  if (!Object.hasOwn(table, name)) throw new Error(`the case has no ${kind} ${name}`)
  const v = table[name] as { $throw?: string } | null
  if (v !== null && typeof v === 'object' && typeof v.$throw === 'string') throw new Error(v.$throw)
  return v
}

/** One of the case's own sources (`host`, `memory`), or its failure. */
function own(name: 'host' | 'memory' | 'alerts' | 'errors'): unknown {
  h.touched++
  const v = h.sources[name] as { $throw?: string } | undefined
  if (v === undefined) throw new Error(`the case has no ${name}`)
  if (typeof v.$throw === 'string') throw new Error(v.$throw)
  return v
}

/**
 * A write's flow, run once on the case's disposable state: handed the input
 * the fixture names (and, where it takes one, the node's actor), it ends as
 * the fixture says. A flow's own refusal is `{ ok: false, code, reason }`;
 * `started` wraps a value as `{ ok: true, … }`.
 */
async function flow(
  op: string,
  input: unknown,
  opts: { actor?: string; started?: boolean } = {},
): Promise<unknown> {
  h.writes++
  const f = h.sources.flows?.[op]
  if (f === undefined) throw new Error(`the case has no flow ${op}`)
  expect(JSON.stringify(input)).toBe(JSON.stringify(f.input))
  if (opts.actor !== undefined) expect(opts.actor).toBe(`node:${FX.node.name}`)
  const a = f.answer as {
    $refused?: { code: string; reason: string }
    $threw?: string
    $controller?: { code: string; message: string }
  }
  if (a.$refused !== undefined) return { ok: false, ...a.$refused }
  if (a.$threw !== undefined) throw new Error(a.$threw)
  if (a.$controller !== undefined) {
    throw new ControllerError(a.$controller.code as never, a.$controller.message)
  }
  return opts.started === true ? { ok: true, ...(a as object) } : a
}

vi.mock('../../ops', () => ({
  recentAlerts: async () => value('tools', 'alerts.recent'),
  updateStatus: async () => value('tools', 'updates.status'),
  changelog: async () => value('tools', 'updates.changelog'),
  storageHealth: async () => value('tools', 'health.storage'),
  jobsStatus: async () => value('tools', 'jobs.status'),
  // `loadUpdates` reads the queue first, and a moving queue throws there.
  pendingUpdates: async () => {
    h.touched++
    if (h.sources.moving !== undefined) throw new Error(h.sources.moving)
    return h.sources.pending
  },
  errorSummary: async (_ctx: unknown, hours: number, opts: { samples?: boolean }) => {
    if (opts.samples !== false) throw new Error('the Overview reads no log lines')
    if (!Number.isInteger(hours)) throw new Error('hours')
    return { notice: '', content: own('errors') }
  },
}))
vi.mock('../../../modules/monitoring/data/alerts', () => ({
  loadAlerts: async () => own('alerts'),
}))
vi.mock('../../../lib/dashboard/health', () => ({
  loadHealth: async () => value('tools', 'health'),
}))
vi.mock('../../pending-apply', () => ({
  pendingApply: async () => {
    h.touched++
    const v = h.sources.applyBar as { $error?: { code: string; message: string } } | undefined
    // No answer at all: what the controller's side says for one.
    if (v === undefined) throw new Error('the controller could not answer this request')
    if (v.$error !== undefined) {
      throw new ControllerError(v.$error.code as never, v.$error.message)
    }
    return v
  },
}))
vi.mock('../../../modules/system/data/host', () => ({ loadHost: async () => own('host') }))
vi.mock('../../../modules/system/data/memory', () => ({ loadMemory: async () => own('memory') }))
vi.mock('../../../lib/dashboard/box-head', () => ({
  loadBoxHead: async () => value('ops', 'machines.box_head'),
}))
vi.mock('../../../lib/dashboard/machines', () => ({
  loadMachines: async () => value('ops', 'machine.list'),
}))
vi.mock('../../../lib/dashboard/node-system', () => ({
  // The controller's `machine.report` value, its processor history from the
  // case's `cpu` (the page's reader on both sides).
  loadNodeSystem: async (_ctx: unknown, id: string, opts: unknown) => {
    if (JSON.stringify(opts) !== JSON.stringify({ ios: true, watch: true })) {
      throw new Error('the phone page asks for the phone’s and the watch’s lists')
    }
    const v = value('ops', 'machine.report') as Record<string, unknown> | null
    if (v === null) return null
    const { metricsState: _, ...rest } = v
    return { ...rest, cpuSpark: h.sources.cpu?.[id] ?? [] }
  },
}))
vi.mock('../../../lib/dashboard/accessory-system', () => ({
  loadAccessorySystem: async (_ctx: unknown, _id: string, opts: { releases?: boolean }) => {
    if (opts.releases !== true) throw new Error('the phone page asks for the watch’s list')
    return value('ops', 'machines.accessory_system')
  },
}))
vi.mock('../../../lib/dashboard/node-claude', () => ({
  loadNodeClaude: async () => value('ops', 'claude.node_claude'),
}))
vi.mock('../../update-status', () => ({
  readQueue: async () => {
    h.touched++
    if (h.sources.moving !== undefined) throw new Error(h.sources.moving)
    return h.sources.queue
  },
}))
vi.mock('../../contract/domains/site', () => ({
  siteIdentity: async () => {
    h.touched++
    return { available: true, stale: false, data: { hostname: h.sources.hostname ?? '' } }
  },
}))
vi.mock('../../contract/domains/repo', () => ({
  repoFacts: async () => {
    h.touched++
    const rev = h.sources.engineRev ?? null
    return rev === null
      ? { available: false, stale: false, data: null }
      : { available: true, stale: false, data: { engine: { rev } } }
  },
}))
vi.mock('../../../lib/repo/nodes', async (importOriginal) => ({
  ...(await importOriginal<object>()),
  nodeById: async (id: string) => {
    h.touched++
    return h.machines.find((m) => m.node.id === id)?.node
  },
  listNodes: async () => value('ops', 'machines.machine_nodes'),
}))

/** The controller the routes call, answering from the case's operations. */
const ctx = {
  controller: {
    call: async (method: string, p?: { actor?: string }) => {
      // The Apply and its discard: the controller's answers, from the case's
      // flow and operation (Daedalus 1.0, 6.5.6).
      if (method === 'apply.run') {
        const a = (await flow('apply', {}, { actor: p?.actor })) as {
          ok?: false
          code?: string
          reason?: string
          id?: string
          changed?: unknown[]
        }
        return a.ok === false
          ? { outcome: a.code, id: null, operation: null, changed: [], reason: a.reason }
          : { outcome: 'started', id: a.id, operation: null, changed: a.changed, reason: '' }
      }
      if (method === 'apply.discard') {
        h.writes++
        const v = value('ops', 'apply.discard') as
          | { ok: true; value: Record<string, unknown> }
          | { ok: false; reason: string }
        return v.ok ? { ...v.value, reason: null } : { discarded: [], kept: [], reason: v.reason }
      }
      if (method === 'system.info' || method === 'claude.status' || method === 'claude.roster') {
        h.touched++
        const v = h.sources.api?.[method] as { $error?: { code: string; message: string } }
        // No answer at all: what the controller's side says for one.
        if (v === undefined) throw new Error('the controller could not answer this request')
        if (v.$error !== undefined) {
          throw new ControllerError(v.$error.code as never, v.$error.message)
        }
        return v
      }
      const op: Record<string, string> = {
        'actions.get': 'claude.action',
        'nodes.command': 'machine.command',
        'claude.restart': 'claude.restart',
        'claude.session': 'claude.session',
        'nodes.claude_session': 'claude.session',
      }
      const name = op[method]
      if (name === undefined) throw new Error(`the test's controller was called: ${method}`)
      if (method !== 'actions.get') h.writes++
      return value('ops', name)
    },
  },
} as unknown as Ctx

const NODE: NodeIdentity = { ...FX.node, state: 'approved' }
const TOKEN = `dnode_${'t'.repeat(43)}`
const NONCE = '0123456789abcdef0123456789abcdef'

function deps(identity: NodeIdentity | null = NODE): ApiDeps {
  return {
    identify: async (t) => (t === TOKEN ? identity : null),
    stamp: () => undefined,
    ctx: async () => ctx,
  }
}

function req(c: Case, headers: Record<string, string> = {}, token: string = TOKEN): Request {
  return new Request(
    `https://daedalus-app.example.org${c.path}${c.query === '' ? '' : `?${c.query}`}`,
    {
      method: c.method,
      headers: {
        authorization: `Bearer ${token}`,
        ...(c.body === undefined ? {} : { 'content-type': 'application/json' }),
        ...headers,
      },
      ...(c.body === undefined ? {} : { body: JSON.stringify(c.body) }),
    },
  )
}

/** The operation the controller would plan for this case. */
function planned(c: Case): string {
  const m = matchRoute(c.method, c.path.slice('/api/v1'.length))
  if (m === null) throw new Error(`${c.name}: no route`)
  const op = targetOf(m.route, c.body ?? {})
  if (op === undefined) throw new Error(`${c.name}: no operation`)
  return op
}

const nodeHeader = encodeURIComponent(JSON.stringify(FX.node))

// Operations whose Node half is gone: the controller alone answers them, so
// only the authorize-only grant is Node's (6.8.6: the apps list).
const RETIRED = new Set(['apps.list'])
const retired = (c: Case) => RETIRED.has(planned(c))

beforeEach(() => {
  h.writes = 0
  h.touched = 0
  h.machines = FX.machines
  vi.spyOn(console, 'info').mockImplementation(() => undefined)
  vi.spyOn(console, 'warn').mockImplementation(() => undefined)
})

// The cases whose reply holds what only the controller reads now: Claude
// Code's release gap (`api.claude.feeds`, 6.2.4). The app leaves it null and
// the controller fills it, so the app's half of these is not the fixture's.
const CONTROLLER_FILLS = new Set(['Claude on the box and a Mac'])

// The update writes the controller alone serves since wave 6.7.7 (agent
// web/mcp/writes.rs): this side authorizes them and answers nothing else, so
// a case their flow answers is the controller's to hold (phone.rs's test).
const CONTROLLER_ONLY = new Set([
  'image.update',
  'updates.queue_run',
  'updates.queue_add',
  'updates.queue_remove',
  'updates.queue_clear',
  'engine.update',
  'claude_code.update',
])
const controllerOnly = (c: Case) => c.sources.flows !== undefined && CONTROLLER_ONLY.has(planned(c))

describe.each(FX.cases)('$name', (c) => {
  beforeEach(() => {
    h.sources = c.sources
    if (c.sources.now !== undefined) {
      vi.useFakeTimers({ toFake: ['Date'] })
      vi.setSystemTime(c.sources.now)
    }
  })
  afterEach(() => {
    vi.useRealTimers()
  })

  it.skipIf(CONTROLLER_FILLS.has(c.name) || retired(c))('answers as the fixture says', async () => {
    const r = await handleApiV1(req(c), deps())
    if (controllerOnly(c)) {
      expect(r.status).toBe(503)
      expect(h.writes).toBe(0)
      return
    }
    expect(r.status).toBe(c.expect.status)
    expect(await r.text()).toBe(JSON.stringify(c.expect.body))
    expect(r.headers.get('cache-control')).toBe('no-store')
    expect(r.headers.get('x-controller-phone-node')).toBeNull()
    expect(h.writes).toBe(c.writes ?? 0)
  })

  it.skipIf(CONTROLLER_FILLS.has(c.name) || retired(c))(
    'at both, names the node beside the same reply',
    async () => {
      const r = await runOnControllerSocket(() =>
        handleApiV1(req(c, { 'x-controller-phone-operation': planned(c) }), deps()),
      )
      if (controllerOnly(c)) {
        expect(r.status).toBe(503)
        return
      }
      expect(r.status).toBe(c.expect.status)
      expect(await r.text()).toBe(JSON.stringify(c.expect.body))
      if (r.status === 200) expect(r.headers.get('x-controller-phone-node')).toBe(nodeHeader)
    },
  )

  it('at rust, grants without running anything', async () => {
    const r = await runOnControllerSocket(() =>
      handleApiV1(
        req(c, {
          'x-controller-phone-operation': planned(c),
          'x-controller-authorize-only': NONCE,
        }),
        deps(),
      ),
    )
    expect(r.status).toBe(204)
    expect(await r.text()).toBe('')
    expect(r.headers.get('x-controller-authorize-only')).toBe(NONCE)
    expect(r.headers.get('x-controller-phone-node')).toBe(nodeHeader)
    const actor = r.headers.get('x-controller-actor')
    expect(actor !== null).toBe(c.method === 'POST')
    expect(h.touched + h.writes).toBe(0)
  })

  it('refuses a revoked token before any grant', async () => {
    const r = await runOnControllerSocket(() =>
      handleApiV1(
        req(c, {
          'x-controller-phone-operation': planned(c),
          'x-controller-authorize-only': NONCE,
        }),
        deps(null),
      ),
    )
    expect(r.status).toBe(401)
    expect(r.headers.get('www-authenticate')).toBe('Bearer realm="daedalus"')
    expect(await r.text()).toBe(
      JSON.stringify({ error: { code: 'unauthorized', message: 'bad or missing node token' } }),
    )
    expect(r.headers.get('x-controller-authorize-only')).toBeNull()
    expect(h.touched + h.writes).toBe(0)
  })
})

describe('the controller’s headers', () => {
  const me = FX.cases.find((c) => c.path === '/api/v1/me') as Case
  const discard = FX.cases.find((c) => c.path === '/api/v1/apply/discard') as Case

  it('are refused off the controller’s socket', async () => {
    const variants: Record<string, string>[] = [
      { 'x-controller-phone-operation': 'identity.me' },
      { 'x-controller-phone-operation': 'identity.me', 'x-controller-authorize-only': NONCE },
      { 'x-controller-authorize-only': NONCE },
    ]
    for (const headers of variants) {
      h.sources = me.sources
      const r = await handleApiV1(req(me, headers), deps())
      expect(r.status).toBe(400)
      expect(r.headers.get('x-controller-phone-node')).toBeNull()
    }
    expect(h.touched).toBe(0)
  })

  it('must name the operation this request selects, and a nonce of the right shape', async () => {
    for (const [c, headers] of [
      [me, { 'x-controller-phone-operation': 'apps.list' }],
      [me, { 'x-controller-authorize-only': NONCE }],
      [me, { 'x-controller-phone-operation': 'identity.me', 'x-controller-authorize-only': 'x' }],
      [discard, { 'x-controller-phone-operation': 'apply', 'x-controller-authorize-only': NONCE }],
    ] as const) {
      h.sources = c.sources
      const r = await runOnControllerSocket(() => handleApiV1(req(c, headers), deps()))
      expect(r.status).toBe(400)
      expect(await r.text()).toBe(
        JSON.stringify({ error: { code: 'bad_request', message: 'bad request' } }),
      )
    }
    expect(h.touched + h.writes).toBe(0)
  })

  it('never outrun the door’s own checks', async () => {
    const alerts = FX.cases.find((c) => c.path === '/api/v1/alerts') as Case
    const r = await runOnControllerSocket(() =>
      handleApiV1(
        req(
          { ...alerts, query: 'hours=500' },
          { 'x-controller-phone-operation': 'alerts.recent', 'x-controller-authorize-only': NONCE },
        ),
        deps(),
      ),
    )
    expect(r.status).toBe(400)
    expect(r.headers.get('x-controller-authorize-only')).toBeNull()
  })
})

it('names each route’s catalog operation', () => {
  expect(PHONE.length).toBe(ROUTES.length)
  for (const [method, path, ops] of PHONE) {
    const r = ROUTES.find((x) => x.method === method && `/api/v1${x.path}` === path)
    expect(r, path).toBeDefined()
    if (r === undefined) continue
    if (ops.includes(' / ')) {
      expect(r.operation, path).toBeDefined()
      expect(TARGETS[`${method} ${r.path}`]).toBeUndefined()
    } else {
      expect(TARGETS[`${method} ${r.path}`], path).toBe(ops)
    }
  }
  expect(Object.keys(TARGETS).length).toBe(PHONE.filter(([, , o]) => !o.includes(' / ')).length)
})
