// Records what Node's real TypeScript answers for the create form and a new
// app's create (lib/apps/create.ts, image-gate.ts, core/builds/link.ts), on
// synthetic worlds, into create.json:
// [{op, case, input: {world, args}, output: {value, calls, log}}].
// GitHub, the box's registry, the store and the register are faked by
// module; the 15-second repo-build cache is a pass-through, so every case
// asks afresh.
import { registerHooks } from 'node:module'

type World = Record<string, unknown>
const g = globalThis as unknown as { __w: World & { calls: unknown[] } }

const mock = (code: string) => ({
  shortCircuit: true,
  url: 'data:text/javascript,' + encodeURIComponent(`const w = () => globalThis.__w;\n${code}`),
})
const MOCKS: Record<string, string> = {
  '/lib/repo/apps.ts': `
    const row = (a) => a && { ...a, updatedAt: new Date(a.updatedAt) }
    export async function listApps() { return w().apps.map(row) }
    export async function listAppNames() { return w().apps.map((a) => a.name) }
    export async function markFirstImage() { return false }
    export async function getApp(name) { return row(w().apps.find((a) => a.name === name) ?? (w().created && w().created.name === name ? w().created : undefined)) }
    export async function createApp(input) {
      w().calls.push({ create: input })
      if (w().createThrows) throw new Error(w().createThrows)
      return { name: input.name }
    }`,
  '/host/github-repos.ts': `export async function listRepos() { return structuredClone(w().repos) }`,
  '/host/nix-manifest.ts': `export async function manifestEntries() { return w().manifestNames.map((name) => ({ name })) }`,
  '/host/contract/domains/publishing.ts': `export async function publishingFacts() { return { takenHostnames: [], reservedLabels: structuredClone(w().reserved) } }`,
  '/core/github-app.ts': `
    export async function repoFileExists(_ctx, full, path) {
      w().calls.push({ file: [full, path] })
      return w().files[path] ?? 'absent'
    }
    export async function listInstallationRepos() { return structuredClone(w().installation) }`,
  '/host/registry.ts': `
    export async function imagePresence() { return 'absent' }
    export async function imageInfo(repo, reference) {
      w().calls.push({ image: [repo, reference] })
      return { digest: w().digest }
    }`,
  '/lib/repo/builds.ts': `
    export async function pinGithubRepoId(id, repoId) {
      w().calls.push({ pin: [id, repoId] })
      if (w().raced !== undefined) {
        const a = w().apps.find((x) => x.id === id) ?? w().created
        if (a) a.githubRepoId = w().raced
        return false
      }
      return true
    }`,
  '/core/builds/actions.ts': `
    export async function buildNow(input) {
      w().calls.push({ build: input })
      return structuredClone(w().buildStart)
    }`,
  '/lib/cache.ts': `export function swrCache() { return { get: (_k, f) => f() } }`,
  '/host/site-registry.ts': `
    export const isAwaitingEntry = (e) => typeof e === 'object' && e !== null && e.awaitingImage === true
    export async function readCommittedRegistry() {
      const text = w().committed
      if (text === null) return null
      const doc = JSON.parse(text)
      return { text, schemaVersion: doc.schemaVersion, apps: doc.apps }
    }`,
  '/host/register.ts': `
    export async function readRegisterStatus() { return { state: 'idle' } }
    export async function startRegister(_ctx, req) {
      w().calls.push({ register: req.summary })
      return structuredClone(w().registerStart)
    }`,
  '/host/apply-flow.ts': `export async function commitSwitch() { return true }`,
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

const logged: string[] = []
console.info = (...a: unknown[]) => void logged.push(a.join(' '))
console.warn = console.info
console.log = console.info

const A = '/w/app/src/'
const create = await import(A + 'lib/apps/create.ts')
const gate = await import(A + 'lib/apps/image-gate.ts')
const link = await import(A + 'core/builds/link.ts')

const SITE = { baseDomain: 'example.test', owner: 'octo', registryHost: 'registry.example.test' }
const app = (name: string, over: Record<string, unknown> = {}) => ({
  id: `id-${name}`, name, stage: 'lab', awaitingImage: true, managedInNix: false, sourceMode: 'registry',
  deployEnable: true, image: null, hostname: null, postgres: false, objectStorage: false, litellm: false,
  prometheus: false, mail: false, authMode: 'none', authHealthPath: null, authIsolated: false,
  authAllowedGroups: null, authBypassRule: null, egressContainer: null, egressHostPort: null, limitCpus: null,
  limitMemoryMb: null, limitPids: null, description: 'new', notes: {}, githubRepoId: null, buildStrategy: 'auto',
  buildPublish: 'live', railpackEnv: {}, buildOnBox: true, updatedAt: '2026-12-01T10:00:00.000Z',
  envVars: [], tasks: [], ...over,
})
const base = (over: World = {}): World => ({
  apps: [app('iris', { awaitingImage: false, githubRepoId: 7 })],
  manifestNames: ['iris', 'daedalus'],
  reserved: { hooks: 'is the webhook' },
  repos: { repos: [{ name: 'iris' }, { name: 'newapp' }], status: 'ok' },
  files: {},
  digest: null,
  installation: { ok: true, repos: [{ id: 41, name: 'NewApp', fullName: 'octo/NewApp' }] },
  buildStart: { ok: true, id: 'b-1' },
  committed: '{"schemaVersion": 2, "apps": {}}\n',
  registerStart: { ok: true, id: 'reg-1' },
  created: app('newapp'),
  ...over,
})

const out: unknown[] = []
async function record(op: string, c: string, world: World, args: unknown, run: (ctx: unknown) => Promise<unknown>) {
  const input = structuredClone({ world, args })
  g.__w = { ...structuredClone(world), calls: [] }
  logged.length = 0
  let value: unknown
  try {
    value = await run({ site: SITE, controller: {} })
  } catch (e) {
    value = { threw: (e as Error).message }
  }
  out.push({ op, case: c, input, output: { value: value ?? null, calls: g.__w.calls, log: [...logged] } })
}

await record('options', 'lists', base(), {}, async () => create.loadNewAppOptions())
await record('options', 'repos say why not', base({ repos: { repos: [], status: 'no-installation', taken: 'shadowed' } }), {}, async () => create.loadNewAppOptions())

const gateCases: [string, Record<string, unknown>][] = [
  ['default', { name: 'a', image: null, sourceMode: 'registry', managedInNix: false }],
  ['blank', { name: 'a', image: '   ', sourceMode: 'registry', managedInNix: false }],
  ['tag', { name: 'a', image: 'registry.example.test/team/a:v1', sourceMode: 'registry', managedInNix: false }],
  ['digest', { name: 'a', image: ' registry.example.test/a@sha256:abc ', sourceMode: 'registry', managedInNix: false }],
  ['another registry', { name: 'a', image: 'ghcr.io/x/a:1', sourceMode: 'registry', managedInNix: false }],
  ['bare host', { name: 'a', image: 'registry.example.test/', sourceMode: 'registry', managedInNix: false }],
  ['empty tag', { name: 'a', image: 'registry.example.test/a:', sourceMode: 'registry', managedInNix: false }],
  ['newline in tag', { name: 'a', image: 'registry.example.test/a:x\ny', sourceMode: 'registry', managedInNix: false }],
  ['lookalike host', { name: 'a', image: 'registryXexample.test/a', sourceMode: 'registry', managedInNix: false }],
  ['local source', { name: 'a', image: null, sourceMode: 'local', managedInNix: false }],
  ['nix-declared', { name: 'a', image: null, sourceMode: 'registry', managedInNix: true }],
]
for (const [c, a] of gateCases) {
  await record('gate', c, base(), a, async () => gate.gatedReference(SITE as never, a as never))
}

const pf = (c: string, world: World, name: string, image: string | null) =>
  record('preflight', c, world, { name, image }, async (ctx) => create.appPreflight(ctx as never, { name, image }))
await pf('missing, railpack', base({ files: { 'railpack.json': 'present' } }), 'newapp', null)
await pf('present, dockerfile', base({ digest: 'sha256:aa', files: { Dockerfile: 'present' } }), 'newapp', 'registry.example.test/newapp:v2')
await pf('elsewhere, nothing', base(), 'newapp', 'ghcr.io/x/y')
await pf('railpack unknown', base({ files: { 'railpack.json': 'unknown' } }), 'newapp', null)
await pf('dockerfile unknown', base({ files: { Dockerfile: 'unknown' } }), 'newapp', '  ')

const ln = (c: string, world: World, a: Record<string, unknown>) =>
  record('link', c, world, { app: a }, async (ctx) => link.linkAppRepo(ctx as never, a as never))
await ln('already pinned', base(), app('iris', { githubRepoId: 7 }))
await ln('pinned now', base(), app('newapp'))
await ln('github did not say', base({ installation: { ok: false, reason: 'rate limited' } }), app('newapp'))
await ln('not visible', base({ installation: { ok: true, repos: [{ id: 9, name: 'other', fullName: 'octo/other' }] } }), app('newapp'))
await ln('raced', base({ raced: 99 }), app('newapp'))

const cr = (c: string, world: World, a: Record<string, unknown>) =>
  record('create', c, world, { app: a }, async (ctx) => create.createAppLinked(ctx as never, a, 'alice'))
const form = { name: 'newapp', stage: 'live', description: 'A new app', postgres: true, objectStorage: false, litellm: false, prometheus: false }
await cr('linked, registered, built', base(), form)
await cr('invalid', base(), { ...form, stage: 'sideways' })
await cr('store refuses', base({ createThrows: 'duplicate key value violates unique constraint "apps_name_idx"' }), form)
await cr('not read back', base({ created: null }), form)
await cr('not linked', base({ installation: { ok: true, repos: [] } }), form)
await cr('box builds off', base({ created: app('newapp', { buildOnBox: false }) }), form)
await cr('register and build refused', base({ registerStart: { ok: false, reason: 'a register is running' }, buildStart: { ok: false, reason: 'queue full' } }), form)

for (const x of out) process.stdout.write(JSON.stringify(x) + '\n')
