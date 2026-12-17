// Records what Node's real TypeScript asks of the root helper for the deploy
// platform's verbs, and what it refuses first (lib/apps/secrets.ts,
// tasks.ts, workspaces.ts, host/{root,secret-set,task-run,workspaces}.ts,
// core/github-app.ts's token refresh), into verbs.json:
// [{op, case, input: {world, args}, output: {value, calls, log}}].
//
// The controller is faked at its one door, `ctx.controller.call('root.run')`,
// so every request below is the real one, selectors and wait included. The
// registry, the env snapshot, the manifest, the seal and the off-box list are
// faked by module. Every "value" here is a placeholder: no real variable is
// read or recorded.
import { registerHooks } from 'node:module'

type World = Record<string, unknown>
const g = globalThis as unknown as { __w: World & { calls: unknown[] } } & Record<string, unknown>

const mock = (code: string) => ({
  shortCircuit: true,
  url: 'data:text/javascript,' + encodeURIComponent(`const w = () => globalThis.__w;\n${code}`),
})
const MOCKS: Record<string, string> = {
  '/lib/repo/apps.ts': `
    const row = (a) => a && { ...a, updatedAt: new Date(a.updatedAt) }
    export async function listApps() { return w().apps.map(row) }
    export async function getApp(name) { return row(w().apps.find((a) => a.name === name)) }`,
  '/host/env-snapshot.ts': `
    export async function readEnvSnapshot() { return structuredClone(w().snapshot) }`,
  '/host/nix-manifest.ts': `
    export async function readNixManifest() { return { registry: { apps: Object.fromEntries(w().applied.map((n) => [n, {}])) } } }`,
  '/core/vault.ts': `
    export async function sealAppSecret(app, value) {
      w().calls.push({ seal: [app, value] })
      return structuredClone(w().seal)
    }`,
  '/core/offbox/index.ts': `
    export async function listExternalApps() { return structuredClone(w().sites) }`,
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
const realNow = Date.now
Date.now = () => (g.__w ? (g.__w.now as number) : realNow())

const A = '/w/app/src/'
const secrets = await import(A + 'lib/apps/secrets.ts')
const tasks = await import(A + 'lib/apps/tasks.ts')
const ws = await import(A + 'lib/apps/workspaces.ts')
const gh = await import(A + 'core/github-app.ts')
const root = await import(A + 'host/root.ts')

const SITE = { baseDomain: 'example.test', owner: 'octo', registryHost: 'registry.example.test' }
const app = (name: string, over: Record<string, unknown> = {}) => ({
  id: `id-${name}`, name, stage: 'lab', awaitingImage: false, managedInNix: false, sourceMode: 'registry',
  deployEnable: true, image: null, hostname: null, postgres: true, objectStorage: false, litellm: false,
  prometheus: false, mail: false, authMode: 'native', authHealthPath: null, authIsolated: false,
  authAllowedGroups: null, authBypassRule: null, egressContainer: null, egressHostPort: null, limitCpus: null,
  limitMemoryMb: null, limitPids: null, description: '', notes: {}, githubRepoId: null, buildStrategy: 'auto',
  buildPublish: 'live', railpackEnv: {}, buildOnBox: true, updatedAt: '2026-12-01T10:00:00.000Z',
  envVars: [{ key: 'MODE', value: 'placeholder-mode', note: null }],
  tasks: [{ taskId: 'nightly', schedule: 'daily', command: ['x'], timeoutSec: 60 }],
  ...over,
})
const v = (key: string, value: string, secret: boolean) => ({ key, value, secret, origin: 'image', group: 'other', note: null })

const base = (over: World = {}): World => ({
  now: 1_780_000_000_000,
  apps: [app('iris'), app('fresh', { awaitingImage: true }), app('Mixed')],
  applied: ['iris'],
  snapshot: { vars: [v('DATABASE_URL', 'placeholder-url', true), v('MODE', 'placeholder-mode', false), v('PATH', '/bin', false)], takenAt: null, available: true },
  seal: { ok: true, value: 'ENC[placeholder]' },
  sites: [{ id: 'pages:octo/blog', repo: 'Octo/Blog' }, { id: 'vercel:shop', repo: null }],
  answer: { outcome: 'done', detail: 'ok' },
  ...over,
})

const out: unknown[] = []
async function record(op: string, c: string, world: World, args: Record<string, unknown>, run: (ctx: unknown) => Promise<unknown>) {
  const input = structuredClone({ world, args })
  g.__w = { ...structuredClone(world), calls: [] }
  logged.length = 0
  const ctx = {
    site: SITE,
    controller: {
      async call(method: string, params: unknown, opts: unknown) {
        g.__w.calls.push({ call: [method, params, opts] })
        const a = g.__w.answer as Record<string, unknown>
        if (a.throw) throw new Error(a.throw as string)
        return a
      },
    },
  }
  let value: unknown
  try {
    value = await run(ctx)
  } catch (e) {
    value = { threw: (e as Error).message }
  }
  // The refresh is not awaited by its caller: let its log land.
  await new Promise((r) => setTimeout(r, 0))
  out.push({ op, case: c, input, output: { value: value ?? null, calls: g.__w.calls, log: [...logged] } })
}

// reveal (Node's door: masked only, any admin)
const rv = (c: string, world: World, name: string, key: string) =>
  record('reveal', c, world, { name, key }, async () => secrets.revealAppEnvVar({ name, key }))
await rv('a masked variable', base(), 'iris', 'DATABASE_URL')
await rv('a declared regular variable', base(), 'iris', 'MODE')
await rv('an image variable', base(), 'iris', 'PATH')
await rv('not in the snapshot', base(), 'iris', 'NOPE')
await rv('no such app', base(), 'nope', 'MODE')

// secret set / remove
const set = (c: string, world: World, args: { name: string; key: string; value: string; actor: string }) =>
  record('secret_set', c, world, args, async (ctx) => secrets.setAppSecret(ctx as never, args))
await set('sent', base(), { name: 'iris', key: 'API_TOKEN', value: 'placeholder', actor: 'alice' })
await set('the control plane', base(), { name: 'daedalus', key: 'OIDC_CLIENT_SECRET', value: 'placeholder', actor: 'alice' })
await set('not applied', base(), { name: 'fresh', key: 'API_TOKEN', value: 'placeholder', actor: 'alice' })
await set('bad key', base(), { name: 'iris', key: '1BAD', value: 'placeholder', actor: 'alice' })
await set('sops key', base(), { name: 'iris', key: 'sops_mac', value: 'placeholder', actor: 'alice' })
await set('seal refused', base({ seal: { ok: false, reason: 'An empty value is not a secret.' } }), { name: 'iris', key: 'API_TOKEN', value: '', actor: 'alice' })
await set('too large', base({ seal: { ok: true, value: 'x'.repeat(65_537) } }), { name: 'iris', key: 'API_TOKEN', value: 'placeholder', actor: 'alice' })
await set('just fits', base({ seal: { ok: true, value: 'é'.repeat(32_768) } }), { name: 'iris', key: 'API_TOKEN', value: 'placeholder', actor: 'alice' })
await set('odd actor', base(), { name: 'iris', key: 'API_TOKEN', value: 'placeholder', actor: '-Zoë <z@x> 👀' })
await set('controller fails', base({ answer: { throw: 'controller unreachable' } }), { name: 'iris', key: 'API_TOKEN', value: 'placeholder', actor: 'alice' })
await set('no outcome', base({ answer: { outcome: null, detail: 'detached' } }), { name: 'iris', key: 'API_TOKEN', value: 'placeholder', actor: 'alice' })
const rm = (c: string, world: World, args: { name: string; key: string; actor: string }) =>
  record('secret_remove', c, world, args, async (ctx) => secrets.removeAppSecret(ctx as never, args))
await rm('sent', base(), { name: 'iris', key: 'API_TOKEN', actor: 'alice' })
await rm('not applied', base(), { name: 'nope', key: 'API_TOKEN', actor: 'alice' })
await rm('blank actor', base({ answer: { outcome: 'refused', detail: 'no such key' } }), { name: 'iris', key: 'API_TOKEN', actor: '   ' })

// task run
const tr = (c: string, world: World, args: { name: string; task: string; actor: string }) =>
  record('task_run', c, world, args, async (ctx) => tasks.runAppTaskNow(ctx as never, args))
await tr('sent', base(), { name: 'iris', task: 'nightly', actor: 'alice' })
await tr('no such app', base(), { name: 'nope', task: 'nightly', actor: 'alice' })
await tr('no such task', base(), { name: 'iris', task: 'weekly', actor: 'alice' })
await tr('not set up', base(), { name: 'fresh', task: 'nightly', actor: 'alice' })

// workspace clone
const wc = (c: string, world: World, args: { repo: string; actor: string }) =>
  record('clone', c, world, args, async (ctx) => ws.cloneOfferedWorkspace(ctx as never, args))
await wc('a registry app', base(), { repo: 'octo/iris', actor: 'alice' })
await wc('case folded', base(), { repo: 'OCTO/mixed', actor: 'alice' })
await wc('an off-box repo', base(), { repo: 'octo/blog', actor: 'alice' })
await wc('not offered', base(), { repo: 'someone/else', actor: 'alice' })
await wc('another owner', base(), { repo: 'other/iris', actor: 'alice' })

// the token refresh: debounced per process, the answer only logged
const tk = (c: string, world: World, last: number | undefined) =>
  record('token', c, world, { last: last ?? null }, async (ctx) => {
    const memo = globalThis as unknown as { daedalusGithubTokenRefreshAt?: number }
    if (last === undefined) delete memo.daedalusGithubTokenRefreshAt
    else memo.daedalusGithubTokenRefreshAt = last
    return gh.requestTokenRefresh(ctx as never)
  })
await tk('first', base(), undefined)
await tk('within the minute', base(), 1_780_000_000_000 - 59_999)
await tk('a minute on', base(), 1_780_000_000_000 - 60_000)
await tk('minter failed', base({ answer: { outcome: 'failed', detail: 'minter exited 1' } }), undefined)

// the actor label alone
for (const label of ['alice', '-x', 'a/b:c', '   ', '', 'é', '👀', 'x'.repeat(200), ' -a', 'admin@example.test']) {
  await record('actor', label, base(), { label }, async () => root.rootActor(label))
}

for (const x of out) process.stdout.write(JSON.stringify(x) + '\n')
