import { readFileSync, writeFileSync } from 'node:fs'
import { afterEach, expect, it, vi } from 'vitest'
import { withTabInputs } from '../../../core/bridge'
import type { Ctx } from '../../../core/ctx'

// AI › Gateway's and AI › Providers' service reads (wave 6.1.2) against the
// controller's: each case runs the real loaders twice over the same replies,
// once with the controller owning the read (`baseline`, what the app leaves)
// and once without (`expected`, what Node reads). The fixture is the agent's
// too (inputs/modules.rs `routing_matches_node`), which fills `baseline` from
// the same replies through the modules reader's projection and must arrive
// at `expected`. WRITE_ROUTING_FIXTURE=1 rewrites it.

const FIXTURE = new URL(
  '../../../../../agent/src/service/web/daily/inputs/fixtures/routing.json',
  import.meta.url,
)

type Reply = { status: number; body: string } | null
type Case = {
  name: string
  tab: 'gateway' | 'providers'
  gateway: boolean
  tv: boolean
  offered: boolean
  node: 'answers' | 'silent'
  modelInfo: Reply
  subgen: Reply
}

const NODE = {
  id: 'pc',
  name: 'Gaming PC',
  hostname: 'gaming-pc',
  os: 'windows',
  state: 'approved',
  light: false,
  policy: { name: 'gpu', providers: { lemonade: { port: 8000, offer: true } } },
}

vi.mock('../../../lib/repo/nodes', async (original) => ({
  ...(await original<typeof import('../../../lib/repo/nodes')>()),
  listNodes: async () => [NODE],
}))
vi.mock('../../../host/contract/domains/network', async (original) => ({
  ...(await original<typeof import('../../../host/contract/domains/network')>()),
  networkFacts: async () => ({ lanDomain: 'lan' }),
}))
vi.mock('../../../lib/repo/apps', async (original) => ({
  ...(await original<typeof import('../../../lib/repo/apps')>()),
  listAppsLight: async () => [],
}))
vi.mock('./litellm', () => ({ loadLitellm: async () => ({}) }))

const GATEWAY = 'http://litellm:4000'
const SUBGEN = 'http://subgen:9000'

const json = (v: unknown): Reply => ({ status: 200, body: JSON.stringify(v) })
const route = (
  name: string,
  model: string,
  base: string | null,
  info: Record<string, unknown> = {},
): Record<string, unknown> => ({
  model_name: name,
  litellm_params: { model, api_base: base, api_key: 'sk-never-shown' },
  model_info: { id: `id-${name}`, mode: 'chat', db_model: true, daedalus: null, ...info },
})
const table = json({
  data: [
    route('qwen-fast', 'openai/qwen3-4b', 'http://gpu.lan:8000/api/v1', {
      daedalus: { node: 'pc', kind: 'lemonade', id: 'qwen3-4b', rev: '7' },
    }),
    route('hand-gemma', 'openai/gemma-3', 'http://gpu.lan:8000/api/v1'),
    route('other-host', 'openai/llama', 'http://elsewhere:8000/v1'),
    route('whisper', 'openai/whisper-1', `${SUBGEN}/v1`, { db_model: false, mode: null }),
    route('no-base', 'anthropic/claude', null, { id: null }),
    route('bad-base', 'openai/x', 'not a url'),
    route('v6', 'openai/y', 'http://[::1]:7000'),
  ],
})

const report = {
  id: 'pc',
  connected: true,
  received_at: new Date().toISOString(),
  providers: [
    {
      kind: 'lemonade',
      port: 8000,
      version: '9.1.0',
      running: true,
      healthy: true,
      loaded: [],
      models: ['qwen3-4b', 'gemma-3', 'llama'].map((id) => ({
        id,
        labels: [],
        downloaded: true,
        size_gb: null,
        recipe: null,
      })),
      downloads: [],
      backends: [],
      figures: [],
      read_at: new Date().toISOString(),
      error: null,
      actions: [],
      install: null,
      pid: null,
      session: null,
      owner: null,
      no_user_session: false,
      startup: null,
      wanted: null,
    },
  ],
}

const base: Omit<Case, 'name' | 'tab'> = {
  gateway: true,
  tv: true,
  offered: true,
  node: 'answers',
  modelInfo: table,
  subgen: json({ status: 'ok' }),
}
const gw = (name: string, modelInfo: Reply, gateway = true): Case => ({
  ...base,
  name: `gateway, ${name}`,
  tab: 'gateway',
  gateway,
  modelInfo,
})
const pv = (name: string, over: Partial<Case>): Case => ({
  ...base,
  name: `providers, ${name}`,
  tab: 'providers',
  ...over,
})

const CASES: Case[] = [
  gw('a routing table', table),
  gw('no gateway', table, false),
  gw('no answer', null),
  gw('a 500', { status: 500, body: '{"error":"down"}' }),
  gw('a 404', { status: 404, body: '' }),
  gw('not JSON', { status: 200, body: '<html>' }),
  gw('JSON null', { status: 200, body: 'null' }),
  gw('an empty object', json({})),
  gw('an empty table', json({ data: [] })),
  gw('a list, not an object', json([])),
  gw('data that is no list', json({ data: {} })),
  gw('a route that is no object', json({ data: [7] })),
  gw('a route with no name', json({ data: [{ litellm_params: { model: 'm' }, model_info: {} }] })),
  gw('a name that is no string', json({ data: [{ ...route('a', 'm', null), model_name: 5 }] })),
  gw('params that are null', json({ data: [{ ...route('a', 'm', null), litellm_params: null }] })),
  gw('a base that is no string', json({ data: [route('a', 'm', 9 as unknown as string)] })),
  gw('no model_info', json({ data: [{ model_name: 'a', litellm_params: { model: 'm' } }] })),
  gw(
    'a daedalus tag missing its id',
    json({ data: [route('a', 'm', null, { daedalus: { node: 'pc', kind: 'lemonade' } })] }),
  ),
  gw('db_model that is no boolean', json({ data: [route('a', 'm', null, { db_model: 'yes' })] })),
  gw('a second bad route', json({ data: [route('a', 'm', null), { model_name: 'b' }] })),
  pv('everything answers', {}),
  pv('subgen not offered', { offered: false }),
  pv('subgen down', { subgen: null }),
  pv('subgen a 500', { subgen: { status: 500, body: '{}' } }),
  pv('subgen not JSON', { subgen: { status: 200, body: 'ok' } }),
  pv('subgen JSON null', { subgen: { status: 200, body: 'null' } }),
  pv('subgen down, the node silent', { subgen: null, node: 'silent' }),
  pv('subgen answers, the node silent, not offered', { node: 'silent', offered: false }),
  pv('no tv', { tv: false }),
  pv('no tv, the node silent', { tv: false, node: 'silent' }),
  pv('no gateway', { gateway: false }),
  pv('the gateway down', { modelInfo: null }),
  pv('the gateway unreadable', { modelInfo: json({ data: 1 }) }),
  pv('no gateway, no tv', { gateway: false, tv: false }),
]

function ctxFor(c: Case, http: Ctx['http']): Ctx {
  return {
    gateway: c.gateway ? { baseUrl: GATEWAY, apiKey: 'sk-master' } : null,
    http,
    modules: { enabled: (id: string) => (id === 'tv' ? c.tv : false) },
    store: { read: async () => ({ subgen: { offer: c.offered } }) },
    hosts: { service: (name: string) => (name === 'subgen' ? SUBGEN : `http://${name}`) },
    site: { baseDomain: 'example.test' },
    controller: {
      call: async (method: string) => {
        if (method === 'nodes.get') return null
        if (c.node === 'silent') throw new Error('offline')
        return report
      },
    },
  } as unknown as Ctx
}

// The real getJson, over a fetch that answers from the case.
function answering(c: Case) {
  vi.stubGlobal('fetch', async (input: string | URL) => {
    const url = String(input)
    const reply =
      url === `${GATEWAY}/model/info` ? c.modelInfo : url === `${SUBGEN}/status` ? c.subgen : null
    if (reply === null) throw new TypeError('fetch failed')
    return new Response(reply.body === '' ? null : reply.body, { status: reply.status })
  })
}

async function run(c: Case, owned: boolean): Promise<unknown> {
  answering(c)
  const { getJson, getText } = await import('../../../lib/http')
  const ctx = ctxFor(c, { getJson, getText })
  const id = c.tab === 'gateway' ? 'ai.gateway.routes' : 'ai.providers.routing'
  // The Lemonade update is its own input, owned here so nothing asks GitHub.
  const ids = new Set(['ai.providers.feeds', ...(owned ? [id] : [])])
  const load = async () => {
    if (c.tab === 'gateway') {
      const { loadGateway } = await import('./gateway')
      return loadGateway(ctx)
    }
    const { loadProviders } = await import('./providers')
    return loadProviders(ctx)
  }
  // Through JSON, as the reply travels.
  return JSON.parse(JSON.stringify(await withTabInputs(ids, load)))
}

afterEach(() => {
  vi.unstubAllGlobals()
})

it('reads the routing table and subgen as the fixture pins', async () => {
  const rows = []
  for (const c of CASES) {
    const baseline = await run(c, true)
    const expected = await run(c, false)
    rows.push({ ...c, baseline, expected })
  }
  if (process.env.WRITE_ROUTING_FIXTURE === '1') {
    writeFileSync(FIXTURE, `${JSON.stringify(rows, null, 1)}\n`)
    return
  }
  const pinned = JSON.parse(readFileSync(FIXTURE, 'utf8')) as typeof rows
  // `readAt` and the report's ages follow the clock; the fixture keeps the
  // first run's, so compare without them.
  const clockless = (v: unknown): unknown =>
    JSON.parse(JSON.stringify(v, (k, x: unknown) => (k === 'readAt' ? 0 : x)))
  expect(clockless(rows)).toEqual(clockless(pinned))
})
