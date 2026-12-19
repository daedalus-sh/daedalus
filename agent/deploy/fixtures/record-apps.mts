// Records what Node's real TypeScript answers for the app registry's pages
// and a new app's setup (lib/apps/list.ts, detail.ts, manifest-map.ts,
// setup.ts), on synthetic worlds, into apps.json:
// [{op, case, input: {world, args}, output: {value, calls, log}}]. Run by
// record.sh in a throwaway node:24 with no network; the Rust replay
// (deploy/tests/apps.rs) runs the same world through its host fake.
//
// Every read the box answers is faked by module (registerHooks, matched on
// the resolved path): the store's rows, the manifest, the committed
// apps.json, the status files, metrics, probes and snapshots. The decisions
// (asDeclared, driftOf, the export, the register file, setup's steps, the
// pages' shapes) are the real code.
import { registerHooks } from 'node:module'

type World = Record<string, unknown>
const g = globalThis as unknown as { __w: World & { calls: unknown[] } } & Record<string, unknown>
const w = () => g.__w

const mock = (code: string) => ({
  shortCircuit: true,
  url: 'data:text/javascript,' + encodeURIComponent(`const w = () => globalThis.__w;\n${code}`),
})
const ROW = `const row = (a) => a && { ...a, updatedAt: new Date(a.updatedAt) }`
const MOCKS: Record<string, string> = {
  '/lib/repo/apps.ts': `${ROW}
    export async function listApps() {
      const result = w().apps.map(row)
      if (w().afterList) { w().apps = w().afterList; delete w().afterList }
      return result
    }
    export async function getApp(name) { return row(w().apps.find((a) => a.name === name)) }
    export async function markFirstImage(name) {
      w().calls.push({ mark: name })
      const a = w().apps.find((x) => x.name === name)
      if (!a || !a.awaitingImage || w().markRaced) return false
      a.awaitingImage = false
      return true
    }
    export async function listAppNames() { return w().apps.map((a) => a.name) }`,
  '/host/nix-manifest.ts': `export async function manifestEntries() { return structuredClone(w().manifest) }`,
  '/core/offbox/index.ts': `export async function offbox() { return structuredClone(w().offbox) }`,
  '/host/app-icon.ts': `
    export async function appIcon(name, host, reachable) {
      w().calls.push({ icon: [name, host, reachable] })
      return w().icons.includes(name) ? {} : null
    }
    export async function siteIcon(id, host) {
      w().calls.push({ siteIcon: [id, host] })
      return w().icons.includes(id) ? {} : null
    }`,
  '/host/apply.ts': `export async function readApplyStatus() { return structuredClone(w().apply) }`,
  '/host/workspaces.ts': `
    export async function readWorkspaces() { return { data: structuredClone(w().workspaces) } }
    export function workspaceFor(repo, data) {
      const want = repo.toLowerCase()
      return data.workspaces.find((x) => x.remote?.toLowerCase() === want) ?? null
    }`,
  '/lib/apps/deployments.ts': `
    export async function latestDeploy(_ctx, name) {
      const d = w().deploys[name]
      if (d === 'throw') throw new Error('unreadable')
      return d ?? null
    }`,
  '/lib/apps/metrics.ts': `
    export async function appStatuses(_ctx, names) {
      w().calls.push({ statuses: names })
      return Object.fromEntries(names.filter((n) => w().statuses[n]).map((n) => [n, w().statuses[n]]))
    }`,
  '/host/contract/domains/publishing.ts': `export async function publishingFacts() { return structuredClone(w().publishing) }`,
  '/host/deploy.ts': `
    export async function lastDeploy(name) { return w().lastDeploy[name] ?? null }
    export async function pullFailing(name) { return w().pullFailing.includes(name) }`,
  '/lib/dashboard/shotter.ts': `export async function deployShot(name) { return w().shots[name] ?? null }`,
  '/host/register.ts': `
    export async function readRegisterStatus() { return structuredClone(w().register) }
    export async function startRegister(_ctx, req) {
      w().calls.push({ register: req })
      return structuredClone(w().registerStart)
    }`,
  '/host/site-registry.ts': `
    const isRecord = (v) => typeof v === 'object' && v !== null && !Array.isArray(v)
    export const isAwaitingEntry = (entry) => isRecord(entry) && entry.awaitingImage === true
    export async function publicClientSettings() { return {} }
    export async function readCommittedRegistry() {
      const text = w().committed
      if (text === null) return null
      try {
        const doc = JSON.parse(text)
        if (!isRecord(doc) || !isRecord(doc.apps)) return null
        return { text, schemaVersion: doc.schemaVersion, apps: doc.apps }
      } catch { return null }
    }`,
  '/host/apply-flow.ts': `
    export async function commitSwitch() { return w().commit }
    export async function currentChanges() { return { changed: structuredClone(w().changes) } }
    export async function runApply(_ctx, actor) {
      w().calls.push({ apply: actor })
      return structuredClone(w().applyStart)
    }`,
  '/lib/repo/builds.ts': `
    export async function listBuilds(appId, limit) {
      return structuredClone((w().builds[appId] ?? []).slice(0, limit))
    }
    export function toBuildRow(r) { return r }`,
  '/core/builds/actions.ts': `
    export async function buildNow(input) {
      w().calls.push({ build: input })
      return structuredClone(w().buildStart)
    }`,
}
registerHooks({
  resolve(specifier, context, next) {
    const r = next(specifier, context)
    for (const [suffix, code] of Object.entries(MOCKS)) {
      if (r.url.endsWith(suffix)) return mock(code)
    }
    return r
  },
})

// The box registry, as the image gate asks it (host/registry.ts imagePresence).
const REGISTRY_URL = 'https://registry.example.test'
process.env.REGISTRY_URL = REGISTRY_URL
globalThis.fetch = (async (url: string, init: RequestInit) => {
  w().calls.push({ head: String(url), method: init?.method ?? 'GET' })
  const key = String(url).slice(`${REGISTRY_URL}/v2/`.length).replace('/manifests/', ':')
  const s = (w().images as Record<string, unknown> | undefined)?.[key]
  if (s === 'throw') throw new Error('unreachable')
  return new Response(null, { status: typeof s === 'number' ? s : 404 })
}) as typeof fetch

const logged: string[] = []
console.info = (...a: unknown[]) => void logged.push(a.join(' '))
console.warn = console.info
console.log = console.info

const A = '/w/app/src/'
const list = await import(A + 'lib/apps/list.ts')
const detail = await import(A + 'lib/apps/detail.ts')
const map = await import(A + 'lib/apps/manifest-map.ts')
const setup = await import(A + 'lib/apps/setup.ts')
const file = await import(A + 'lib/registry-file.ts')

// ── worlds ─────────────────────────────────────────────────────────────────
const SITE = { baseDomain: 'example.test', owner: 'octo', registryHost: 'registry.example.test' }

const app = (name: string, over: Record<string, unknown> = {}) => ({
  id: `id-${name}`,
  name,
  stage: 'lab',
  awaitingImage: false,
  managedInNix: false,
  sourceMode: 'registry',
  deployEnable: true,
  image: null,
  hostname: null,
  postgres: true,
  objectStorage: false,
  litellm: false,
  prometheus: false,
  mail: false,
  authMode: 'native',
  authHealthPath: null,
  authIsolated: false,
  authAllowedGroups: null,
  authBypassRule: null,
  egressContainer: null,
  egressHostPort: null,
  limitCpus: null,
  limitMemoryMb: null,
  limitPids: null,
  description: `The ${name} app`,
  notes: {},
  githubRepoId: null,
  buildStrategy: 'auto',
  buildPublish: 'live',
  railpackEnv: {},
  buildOnBox: true,
  updatedAt: '2026-12-01T10:00:00.000Z',
  envVars: [],
  tasks: [],
  ...over,
})

// The manifest entry nix would render for a record, as the decoder fills it.
const entry = (a: ReturnType<typeof app>, over: Record<string, unknown> = {}) => ({
  name: a.name,
  managedInNix: a.managedInNix,
  operatorSecrets: false,
  stage: a.stage,
  awaitingImage: false,
  sourceMode: a.sourceMode,
  postgres: a.postgres,
  objectStorage: a.objectStorage,
  litellm: a.litellm,
  prometheus: a.prometheus,
  mail: a.mail,
  hostname: a.hostname,
  deploy: { enable: a.deployEnable },
  image: a.image,
  egress: a.egressContainer ? { container: a.egressContainer, hostPort: a.egressHostPort } : null,
  env: a.envVars.map((e: { key: string; value: string; note: string | null }) => ({ key: e.key, value: e.value, note: e.note })),
  auth: {
    mode: a.authMode,
    healthPath: a.authHealthPath,
    isolated: a.authIsolated,
    allowedGroups: a.authAllowedGroups,
    bypassRule: a.authBypassRule,
  },
  presentation: { description: a.description },
  resources: { cpus: a.limitCpus, memoryMb: a.limitMemoryMb, pids: a.limitPids },
  tasks: a.tasks.map((t: { taskId: string; schedule: string; command: string[]; timeoutSec: number }) => ({
    id: t.taskId,
    schedule: t.schedule,
    command: t.command,
    timeoutSec: t.timeoutSec,
  })),
  notes: a.notes,
  ...over,
})

const STATUS_UP = { state: 'up', containerUp: true, healthy: true, rpm: 3.5, spark: [1, 2, 3] }
const STATUS_DOWN = { state: 'down', containerUp: false, healthy: false, rpm: null, spark: [] }

const iris = app('iris', {
  hostname: 'qr.example.test',
  envVars: [{ key: 'MODE', value: 'a b', note: 'spaced' }],
  tasks: [{ taskId: 'nightly', schedule: '*-*-* 03:00:00', command: ['node', 'x.js'], timeoutSec: 900 }],
  notes: { zeta: '1', alpha: '2' },
  limitCpus: 1.5,
  limitMemoryMb: 512,
  stage: 'live',
  githubRepoId: 42,
  railpackEnv: { NODE_ENV: 'production' },
})
const daedalus = app('daedalus', { managedInNix: true, sourceMode: 'local', stage: 'lab', postgres: false })
const fresh = app('fresh', { awaitingImage: true, stage: 'live' })
const hermes = app('hermes', { egressContainer: 'gluetun', egressHostPort: 8080, authMode: 'proxy', authHealthPath: '/health', authAllowedGroups: ['admins'] })

const committedOf = (apps: Record<string, unknown>, schemaVersion: unknown = 2) =>
  file.renderRegistryFile({ schemaVersion, apps } as never)

const base = (over: World = {}): World => ({
  site: SITE,
  metric: '',
  env: { WORKSPACE_ROOT: '/home/op/projects' },
  apps: [iris, daedalus, fresh, hermes],
  manifest: [
    entry(iris),
    entry(daedalus, { sourceMode: 'local', stage: 'live', deploy: null, operatorSecrets: true }),
    entry(hermes, { awaitingImage: false }),
  ],
  offbox: {
    sites: [
      { id: 'pages:octo/blog', platform: 'pages', name: 'blog', host: 'blog.example.org', repo: 'Octo/Blog' },
      { id: 'vercel:shop', platform: 'vercel', name: 'shop', host: 'shop.example.org', repo: null },
    ],
    status: { pages: 'ok', vercel: 'not-connected' },
  },
  icons: ['iris', 'pages:octo/blog'],
  apply: { state: 'idle', id: 'apply-1' },
  workspaces: {
    root: '/srv/ws',
    workspaces: [
      { name: 'blog', remote: 'octo/blog', branch: 'main' },
      { name: 'iris', remote: 'OCTO/iris', branch: 'main' },
    ],
  },
  deploys: { iris: { at: '2026-12-02T00:00:00.000Z', result: 'deployed' }, hermes: 'throw' },
  statuses: { iris: STATUS_UP, hermes: STATUS_DOWN },
  publishing: { takenHostnames: ['qr.example.test', 'other.example.test'], reservedLabels: { hooks: 'is the webhook' } },
  lastDeploy: { iris: { digest: 'sha256:aa', at: '2026-12-02T00:00:00.000Z' } },
  pullFailing: ['hermes'],
  shots: { iris: { run: 'r1', file: 'a.png' } },
  register: { state: 'idle' },
  registerStart: { ok: true, id: 'reg-1' },
  committed: committedOf({ iris: map.toRegistryExport([iris as never]).apps.iris, fresh: { ...map.toRegistryExport([fresh as never]).apps.fresh } }),
  commit: true,
  changes: [],
  applyStart: { ok: true, id: 'apply-9' },
  builds: {},
  buildStart: { ok: true, id: 'b-1' },
  lastSetupApply: null,
  ...over,
})

const ctxOf = (world: World) => ({
  site: world.site,
  prom: { controllerMetric: world.metric },
  env: (k: string) => (world.env as Record<string, string>)[k],
  controller: {},
})

// ── record ─────────────────────────────────────────────────────────────────
const out: unknown[] = []
async function record(op: string, c: string, world: World, args: unknown, run: (ctx: ReturnType<typeof ctxOf>) => Promise<unknown>) {
  const input = structuredClone({ world, args })
  g.__w = { ...structuredClone(world), calls: [] }
  if (world.lastSetupApply) g.daedalusSetupApplyV1 = structuredClone(world.lastSetupApply)
  else delete g.daedalusSetupApplyV1
  if (typeof world.registerText === 'string') g.daedalusRegisterTextV1 = world.registerText
  else delete g.daedalusRegisterTextV1
  logged.length = 0
  let value: unknown
  try {
    value = await run(ctxOf(world))
  } catch (e) {
    value = { threw: String((e as Error).message) }
  }
  out.push({
    op,
    case: c,
    input,
    output: {
      value: value === undefined ? null : value,
      calls: g.__w.calls,
      setupApply: g.daedalusSetupApplyV1 ?? null,
      registerText: g.daedalusRegisterTextV1 ?? null,
      log: [...logged],
    },
  })
}

// drift and the export, record by record
const driftCases: [string, unknown, unknown][] = [
  ['in step', iris, entry(iris)],
  ['nix-declared never drifts', daedalus, entry(daedalus, { stage: 'live' })],
  ['awaiting never drifts', fresh, undefined],
  ['not in the manifest', iris, undefined],
  ['manifest awaiting', iris, entry(iris, { awaitingImage: true })],
  ['notes reordered', iris, entry(iris, { notes: { alpha: '2', zeta: '1' } })],
  ['notes changed', iris, entry(iris, { notes: { alpha: '3', zeta: '1' } })],
  ['every field', app('x', { stage: 'off', sourceMode: 'local', deployEnable: false, image: 'r/x:1', hostname: 'y.example.test', postgres: false, objectStorage: true, litellm: true, prometheus: true, mail: true, authMode: 'proxy', authHealthPath: '/h', authIsolated: true, authAllowedGroups: ['g'], authBypassRule: 'Path(`/x`)', egressContainer: 'c', egressHostPort: 9, limitCpus: 2, limitMemoryMb: 1, limitPids: 3, description: 'd', notes: { a: 'b' }, envVars: [{ key: 'K', value: 'v', note: null }], tasks: [{ taskId: 't', schedule: 's', command: ['a'], timeoutSec: 1 }] }), entry(app('x'))],
  ['deploy default from source mode', app('y', { sourceMode: 'local', deployEnable: false }), entry(app('y', { sourceMode: 'local' }), { deploy: null })],
  ['deploy default true for registry', app('y', { deployEnable: false }), entry(app('y'), { deploy: null })],
  ['argv is not joined', app('t', { tasks: [{ taskId: 't', schedule: 's', command: ['echo', 'a b'], timeoutSec: 1 }] }), entry(app('t', { tasks: [{ taskId: 't', schedule: 's', command: ['echo', 'a', 'b'], timeoutSec: 1 }] }))],
  ['env note null vs absent', app('e', { envVars: [{ key: 'K', value: 'v', note: null }] }), entry(app('e'), { env: [{ key: 'K', value: 'v', note: null }] })],
  ['cpus 1 vs 1.0', app('c', { limitCpus: 1 }), entry(app('c'), { resources: { cpus: 1, memoryMb: null, pids: null } })],
]
for (const [c, rec, man] of driftCases) {
  await record('drift', c, base(), { record: rec, manifest: man ?? null }, async () =>
    map.driftOf({ ...(rec as object), updatedAt: new Date() } as never, man as never),
  )
}
await record('export', 'every shape', base(), { records: [hermes, iris, daedalus, fresh, app('a-b', { authHealthPath: '', authBypassRule: '', egressContainer: '' })] }, async () =>
  file.renderRegistryFile(map.toRegistryExport([hermes, iris, daedalus, fresh, app('a-b', { authHealthPath: '', authBypassRule: '', egressContainer: '' })].map((a) => ({ ...a, updatedAt: new Date(a.updatedAt) })) as never)),
)

// the list
await record('list', 'mixed', base(), {}, async (ctx) => list.loadAppList(ctx as never))
await record('list', 'metrics selected', base({ metric: 'apps-list' }), {}, async (ctx) => list.loadAppList(ctx as never))
await record('list', 'empty', base({ apps: [], manifest: [], offbox: { sites: [], status: {} } }), {}, async (ctx) => list.loadAppList(ctx as never))
await record('list', 'new app nix has not set up', base({ manifest: [entry(iris), entry(hermes, { awaitingImage: true })] }), {}, async (ctx) => list.loadAppList(ctx as never))

// the detail
const dt = (c: string, world: World, name: string) =>
  record('detail', c, world, { name }, async (ctx) => detail.loadAppDetail(ctx as never, { name }))
await dt('unknown', base(), 'nope')
await dt('settled and up', base(), 'iris')
await dt('metrics selected', base({ metric: 'apps-get' }), 'iris')
await dt('nix-declared', base(), 'daedalus')
await dt('down, deployed never', base({ lastDeploy: {} }), 'hermes')
await dt('down, deployed once', base(), 'hermes')
await dt('no workspace root yet', base({ workspaces: { root: '', workspaces: [] } }), 'iris')
await dt('awaiting, not registered', base({ committed: committedOf({}) }), 'fresh')
await dt('awaiting, register failed', base({ committed: committedOf({}), register: { state: 'failed', error: 'git refused' } }), 'fresh')
await dt('awaiting, register failed without error', base({ committed: committedOf({}), register: { state: 'failed' } }), 'fresh')
await dt('awaiting, no build yet', base(), 'fresh')
await dt('awaiting, box builds off', base({ apps: [iris, daedalus, { ...fresh, buildOnBox: false }, hermes] }), 'fresh')
const build = (state: string, extra: Record<string, unknown> = {}) => ({ id: `b-${state}`, lane: 'main', publish: 'live', state, error: null, ...extra })
await dt('awaiting, building', base({ builds: { 'id-fresh': [build('running')] } }), 'fresh')
await dt('awaiting, built', base({ builds: { 'id-fresh': [build('candidate-only', { publish: 'candidate' }), build('succeeded')] } }), 'fresh')
await dt('awaiting, build failed', base({ builds: { 'id-fresh': [build('failed', { error: 'railpack: no start command' })] } }), 'fresh')
await dt('awaiting, build cancelled', base({ builds: { 'id-fresh': [build('cancelled')] } }), 'fresh')
await dt('awaiting, a pr build only', base({ builds: { 'id-fresh': [build('succeeded', { lane: 'pr' })] } }), 'fresh')
const unset = base({ manifest: [entry(iris), entry(daedalus)], statuses: {} })
await dt('not set up, apply idle', unset, 'hermes')
await dt('not set up, apply running', { ...unset, apply: { state: 'running', id: 'apply-2' } }, 'hermes')
await dt('not set up, its apply failed', { ...unset, apply: { state: 'failed', id: 'apply-2', error: 'eval error' }, lastSetupApply: { id: 'apply-2', apps: ['hermes'] } }, 'hermes')
await dt('not set up, another apply failed', { ...unset, apply: { state: 'failed', id: 'apply-3', error: 'eval error' }, lastSetupApply: { id: 'apply-2', apps: ['hermes'] } }, 'hermes')

// register
const reg = (c: string, world: World) =>
  record('register', c, world, { actor: 'alice' }, async (ctx) => setup.registerAwaiting(ctx as never, 'alice'))
await reg('in step', base())
await reg('missing file', base({ committed: null }))
await reg('unreadable file', base({ committed: '{"apps": [' }))
await reg('a new app', base({ committed: committedOf({ iris: map.toRegistryExport([iris as never]).apps.iris }) }))
await reg('two new apps', base({ apps: [iris, fresh, app('zed', { awaitingImage: true })], committed: committedOf({ iris: map.toRegistryExport([iris as never]).apps.iris }) }))
await reg('deleted before its image', base({ apps: [iris] }))
await reg('cleared, left for the apply', base({ apps: [iris, { ...fresh, awaitingImage: false }] }))
await reg('commit off', base({ commit: false, committed: committedOf({}) }))
await reg('register refused', base({ committed: committedOf({}), registerStart: { ok: false, reason: 'a register is running' } }))
await reg('hand-written order kept', base({ committed: '{\n  "schemaVersion": 2,\n  "apps": {\n    "iris": {"stage": "live", "z": 1, "a": [1.5]}\n  }\n}\n' }))

// retry
const rt = (c: string, world: World, name: string) =>
  record('retry', c, world, { name, actor: 'alice' }, async (ctx) => setup.retrySetup(ctx as never, name, 'alice'))
await rt('no such app', base(), 'nope')
await rt('nothing to retry', base(), 'iris')
await rt('the register', base({ committed: committedOf({}), register: { state: 'failed', error: 'git refused' } }), 'fresh')
await rt('the build', base({ builds: { 'id-fresh': [build('failed')] } }), 'fresh')
await rt('the build refused', base({ builds: { 'id-fresh': [build('failed')] }, buildStart: { ok: false, reason: 'Box builds are off for fresh.' } }), 'fresh')
const failedApply = { ...unset, apply: { state: 'failed', id: 'apply-2', error: 'eval error' }, lastSetupApply: { id: 'apply-2', apps: ['hermes'] } }
await rt('the apply', { ...failedApply, changes: [{ name: 'hermes', fields: ['set up'] }] }, 'hermes')
await rt('the apply, other changes', { ...failedApply, changes: [{ name: 'hermes', fields: ['set up'] }, { name: 'iris', fields: ['stage'] }, { name: 'hermes', fields: ['set up', 'stage'] }] }, 'hermes')
await rt('the apply refused', { ...failedApply, applyStart: { ok: false, reason: 'an Apply is running' } }, 'hermes')

// the tick: one step for every new app (settleNewApps)
const st = (c: string, world: World) =>
  record('settle', c, world, {}, async (ctx) => setup.settleNewApps(ctx as never))
const settledManifest = [entry(iris), entry(daedalus), entry(hermes)]
await st('nothing to do', base({ apps: [iris, daedalus, hermes], manifest: settledManifest, committed: committedOf({ iris: map.toRegistryExport([iris as never]).apps.iris }) }))
await st('registers a new app', base({ committed: committedOf({ iris: map.toRegistryExport([iris as never]).apps.iris }), manifest: settledManifest }))
// The file that register wrote: committed, it is the registered state.
const registered = ((out.at(-1) as { output: { calls: { register: { appsJson: string } }[] } }).output.calls[0] as { register: { appsJson: string } }).register.appsJson
const awaitingOnly = { committed: registered }
await st('register running', base({ committed: committedOf({}), register: { state: 'running' }, manifest: settledManifest }))
const unregistered = committedOf({ iris: map.toRegistryExport([iris as never]).apps.iris })
await st('register failed, same file', base({ committed: unregistered, register: { state: 'failed' }, manifest: settledManifest, registerText: registered }))
await st('register failed, other file', base({ committed: unregistered, register: { state: 'failed' }, manifest: settledManifest, registerText: 'older' }))
await st('no committed file', base({ committed: null, manifest: settledManifest }))
await st('waits for a published build', base({ ...awaitingOnly, manifest: settledManifest }))
await st('build still running', base({ ...awaitingOnly, manifest: settledManifest, builds: { 'id-fresh': [{ id: 'b1', lane: 'main', publish: 'live', state: 'running', error: null }] } }))
const built = { 'id-fresh': [{ id: 'b0', lane: 'main', publish: 'candidate', state: 'succeeded', error: null }, { id: 'b1', lane: 'main', publish: 'live', state: 'succeeded', error: null }] }
await st('image present, marker cleared, apply', base({ ...awaitingOnly, manifest: settledManifest, builds: built, images: { 'fresh:latest': 200 }, changes: [{ name: 'fresh', fields: ['set up'] }] }))
// Managed file after 6.8.3. The row changes between deciding a
// registration is needed and re-reading it to start the register verb.
const desired = await import(A + 'lib/apps/desired.ts')
const managed = desired.renderExport(desired.exportRegistry([], true), true)
await st('managed register sees intervening edit', base({
  committed: managed, apps: [fresh], manifest: [],
  afterList: [{ ...fresh, description: 'edited after the first read', buildPublish: 'candidate' }],
}))
await st('managed register loses the awaiting row', base({
  committed: managed, apps: [fresh], manifest: [], afterList: [],
}))
await st('managed image publication not visible', base({
  committed: desired.renderExport(desired.exportRegistry([fresh as never], true), true),
  apps: [fresh], manifest: [], builds: built, images: { 'fresh:latest': 404 },
}))
await st('newer live failure masks an old success', base({
  ...awaitingOnly, manifest: settledManifest, images: { 'fresh:latest': 200 },
  builds: { 'id-fresh': [{ ...built['id-fresh'][1], state: 'failed' }, ...built['id-fresh']] },
}))
await st('old publication outside ten newest builds', base({
  ...awaitingOnly, manifest: settledManifest, images: { 'fresh:latest': 200 },
  builds: { 'id-fresh': [...Array.from({ length: 10 }, () => built['id-fresh'][0]), built['id-fresh'][1]] },
}))
await st('image missing', base({ ...awaitingOnly, manifest: settledManifest, builds: built, images: { 'fresh:latest': 404 } }))
await st('registry unreachable', base({ ...awaitingOnly, manifest: settledManifest, builds: built, images: { 'fresh:latest': 'throw' } }))
await st('registry answers 500', base({ ...awaitingOnly, manifest: settledManifest, builds: built, images: { 'fresh:latest': 500 } }))
await st('marker raced', base({ ...awaitingOnly, manifest: settledManifest, builds: built, images: { 'fresh:latest': 200 }, markRaced: true }))
const tagged = (image: string) => app('fresh', { awaitingImage: true, stage: 'live', image })
await st('tagged image', base({ ...awaitingOnly, apps: [iris, daedalus, tagged('registry.example.test/forks/fresh:sha-abc'), hermes], manifest: settledManifest, builds: built, images: { 'forks/fresh:sha-abc': 200 } }))
await st('digest image', base({ ...awaitingOnly, apps: [iris, daedalus, tagged('registry.example.test/fresh@sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef'), hermes], manifest: settledManifest, builds: built }))
await st('a reference the registry cannot take', base({ ...awaitingOnly, apps: [iris, daedalus, tagged('registry.example.test/Fresh:latest'), hermes], manifest: settledManifest, builds: built }))
await st('an image elsewhere', base({ ...awaitingOnly, apps: [iris, daedalus, tagged('ghcr.io/octo/fresh:1'), hermes], manifest: settledManifest, changes: [{ name: 'fresh', fields: ['set up'] }] }))
await st('a local source', base({ ...awaitingOnly, apps: [iris, daedalus, app('fresh', { awaitingImage: true, sourceMode: 'local' }), hermes], manifest: settledManifest }))
await st('apply owed', base({ apps: [iris, daedalus, hermes], committed: committedOf({ iris: map.toRegistryExport([iris as never]).apps.iris }), manifest: [entry(iris), entry(daedalus)], changes: [{ name: 'hermes', fields: ['set up'] }] }))
await st('apply owed, manifest awaiting', base({ apps: [iris, daedalus, hermes], committed: committedOf({ iris: map.toRegistryExport([iris as never]).apps.iris }), manifest: [entry(iris), entry(daedalus), entry(hermes, { awaitingImage: true })], changes: [{ name: 'hermes', fields: ['set up'] }] }))
await st('apply owed, other changes', base({ apps: [iris, daedalus, hermes], committed: committedOf({ iris: map.toRegistryExport([iris as never]).apps.iris }), manifest: [entry(iris), entry(daedalus)], changes: [{ name: 'hermes', fields: ['set up'] }, { name: 'iris', fields: ['stage'] }] }))
await st('apply running', base({ apps: [iris, daedalus, hermes], committed: committedOf({ iris: map.toRegistryExport([iris as never]).apps.iris }), manifest: [entry(iris), entry(daedalus)], apply: { state: 'running', id: 'apply-3' } }))
await st('its apply failed', base({ apps: [iris, daedalus, hermes], committed: committedOf({ iris: map.toRegistryExport([iris as never]).apps.iris }), manifest: [entry(iris), entry(daedalus)], apply: { state: 'failed', id: 'apply-2' }, lastSetupApply: { id: 'apply-2', apps: ['hermes'] } }))
await st('its apply failed, a new app since', base({ apps: [iris, daedalus, hermes, app('zed')], committed: committedOf({ iris: map.toRegistryExport([iris as never]).apps.iris }), manifest: [entry(iris), entry(daedalus)], apply: { state: 'failed', id: 'apply-2' }, lastSetupApply: { id: 'apply-2', apps: ['hermes'] }, changes: [{ name: 'hermes', fields: ['set up'] }, { name: 'zed', fields: ['set up'] }] }))
await st('another apply failed', base({ apps: [iris, daedalus, hermes], committed: committedOf({ iris: map.toRegistryExport([iris as never]).apps.iris }), manifest: [entry(iris), entry(daedalus)], apply: { state: 'failed', id: 'apply-3' }, lastSetupApply: { id: 'apply-2', apps: ['hermes'] }, changes: [{ name: 'hermes', fields: ['set up'] }] }))
await st('apply refused', base({ apps: [iris, daedalus, hermes], committed: committedOf({ iris: map.toRegistryExport([iris as never]).apps.iris }), manifest: [entry(iris), entry(daedalus)], applyStart: { ok: false, reason: 'an Apply is running' } }))

for (const x of out) process.stdout.write(JSON.stringify(x) + '\n')
