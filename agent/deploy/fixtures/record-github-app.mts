// Records what Node's real TypeScript answers for Settings › Integrations ›
// GitHub App and its trusted accounts (core/settings/github-app.ts,
// core/site/trusted-accounts.ts), on synthetic worlds, into github-app.json:
// [{op, case, input: {world, args}, output: {value, calls, store}}]. Run by
// record.sh in a throwaway node:24 with no network; the Rust replay
// (deploy/tests/github_app.rs) runs the same world through its host fake.
//
// Every effect is faked by module (registerHooks, matched on the resolved
// path): the settings store, the committed site, the Apply, the seal, GitHub
// (fetch for the conversion, getJsonResult for the owner, ghAnon for a
// user), the token minter's files and the clock. Private keys are generated
// here, throwaway, and written with their PEM armour replaced by @HEAD@ and
// @FOOT@, so the file holds nothing a scanner reads as a key.
import { generateKeyPairSync } from 'node:crypto'
import { registerHooks } from 'node:module'

type World = Record<string, unknown> & {
  now: number
  seed: number
  store: Record<string, unknown>
  storeThrows?: boolean
  site: unknown
  identityHostname: string | null
  blocker: string | null
  owner: unknown
  conversion: unknown
  seal: unknown
  apply: unknown
  installation: unknown
  others: unknown[]
  desired: { trustedAccounts?: unknown[]; app?: unknown } | null
  user: { status: number; body: unknown }
  gate: unknown
}
type Fake = World & { calls: unknown[] }
const g = globalThis as unknown as { __gh: Fake }
const f = () => g.__gh

const mock = (code: string) => ({
  shortCircuit: true,
  url: 'data:text/javascript,' + encodeURIComponent(`const f = () => globalThis.__gh;\n${code}`),
})
const KEYS = `export const SETTING_KEYS = { githubAppCreation: 'github.app.creation', githubAppPendingApply: 'github.app.pendingApply' }`
const MOCKS: Record<string, string> = {
  '/host/contract/domains/site-doc.ts': `
    export async function readCommittedSite() {
      return f().site === null ? { ok: false, reason: 'none' } : { ok: true, value: { doc: structuredClone(f().site) } }
    }`,
  '/host/contract/domains/site.ts': `
    export async function siteIdentity() { return { data: { controlPlane: { hostname: f().identityHostname } } } }`,
  '/host/apply-flow.ts': `
    export async function secretApplyBlocker() { return f().blocker }
    export async function runSecretApply(_ctx, actor, secret, opts) {
      f().calls.push({ apply: { actor, file: secret.file, name: secret.name, ciphertext: secret.ciphertext,
        site: opts?.extraFiles?.['site.json'] === undefined ? null : JSON.parse(opts.extraFiles['site.json']) } })
      if (f().apply === 'throw') throw new Error('apply unreachable')
      return f().apply
    }`,
  '/core/site/file.ts': `export function renderSiteFile(doc) { return JSON.stringify(doc.github) }`,
  '/core/vault.ts': `
    export async function sealJsonForVault(file, value) {
      f().calls.push({ seal: { file, value } })
      return f().seal
    }`,
  '/lib/http.ts': `
    export async function getJsonResult(url) { f().calls.push({ get: url }); return f().owner }`,
  '/lib/repo/settings.ts': KEYS,
  '/core/github-app.ts': `
    export const GITHUB_API = 'https://api.github.com'
    export const GITHUB_API_VERSION = '2022-11-28'
    export async function installationState() { return f().installation }
    export async function otherInstallations() { return { available: true, stale: false, data: f().others } }
    export async function ghAnon(path) { f().calls.push({ anon: path }); return f().user }
    export async function requestTokenRefresh() { f().calls.push({ refresh: true }) }`,
  '/core/session.ts': `export async function actorOf() { return f().gate }`,
  '/core/site/index.ts': `
    export async function siteEdit() { return { desired: { github: f().desired ?? undefined } } }
    export async function saveSiteEdit(_ctx, patch) { f().calls.push({ save: patch }) }`,
}
registerHooks({
  resolve(specifier, context, next) {
    if (specifier === 'node:crypto' && context.parentURL?.endsWith('/core/settings/github-app.ts')) {
      return mock(`
        import * as c from 'node:crypto'
        export * from 'node:crypto'
        export function randomBytes(n) { return Buffer.alloc(n, f().seed) }`)
    }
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

// The conversion is the only fetch.
globalThis.fetch = (async (url: string) => {
  f().calls.push({ post: String(url) })
  const c = f().conversion as Record<string, unknown>
  if (c.timeout) throw Object.assign(new Error('timed out'), { name: 'TimeoutError' })
  if (c.unreadable) return new Response('not json', { status: 200 })
  if (typeof c.status === 'number') return new Response('', { status: c.status })
  return Response.json(c.body)
}) as typeof fetch
const realNow = Date.now
Date.now = () => (g.__gh ? f().now : realNow())
// `new Date()` reads the clock without Date.now: give it the same fake clock.
const RealDate = Date
globalThis.Date = class extends RealDate {
  constructor(...a: unknown[]) {
    super(...((a.length ? a : [Date.now()]) as []))
  }
} as DateConstructor

const A = '/w/app/src/'
const gh = await import(A + 'core/settings/github-app.ts')
const trust = await import(A + 'core/site/trusted-accounts.ts')

// ── worlds ─────────────────────────────────────────────────────────────────
const T0 = 1_780_000_000_000
const pemOf = (bits: number) =>
  generateKeyPairSync('rsa', { modulusLength: bits }).privateKey.export({ type: 'pkcs1', format: 'pem' }) as string
const KEY = pemOf(2048)
const SHORT = pemOf(1024)
const armour = (s: string) =>
  s.replaceAll('-----BEGIN RSA PRIVATE KEY-----', '@HEAD@').replaceAll('-----END RSA PRIVATE KEY-----', '@FOOT@')

const APP = { id: 101, slug: 'daedalus-example', clientId: 'Iv1.abc', htmlUrl: 'https://github.com/apps/daedalus-example', owner: 'acme', ownerId: 77 }
const site = (o: Record<string, unknown> = {}) => ({
  identity: { baseDomain: 'example.org', controlPlane: 'cp', ...((o.identity as object) ?? {}) },
  github: 'github' in o ? o.github : { trustedAccounts: [{ login: 'friend', id: 5 }], app: null },
})
const installation = (o: Record<string, unknown> = {}) => ({
  available: true,
  stale: false,
  data: {
    version: 1, state: 'ok', reason: null, installationId: 9001, account: { login: 'acme', id: 77 },
    repositorySelection: 'all', token: 'ghs_synthetic', expiresAt: '2026-06-01T00:00:00.000Z',
    missingPermissions: [], mintedAt: '2026-06-01T00:00:00.000Z', ...o,
  },
})
const NO_INSTALLATION = {
  available: false, stale: false,
  data: { version: 1, state: 'error', reason: 'none', installationId: null, account: null, repositorySelection: null, token: null, expiresAt: null, missingPermissions: [], mintedAt: '' },
}
const conversionBody = (o: Record<string, unknown> = {}) => ({
  id: 202, slug: 'daedalus-new', client_id: 'Iv1.new', html_url: 'https://github.com/apps/daedalus-new',
  pem: KEY, webhook_secret: 'whsec', client_secret: 'csec', owner: { id: 77, login: 'acme' },
  permissions: { actions: 'read', pages: 'read', contents: 'read', metadata: 'read', checks: 'write', deployments: 'write', pull_requests: 'write', administration: 'write' },
  events: ['push', 'repository', 'workflow_job'],
  ...o,
})
const STATE = Buffer.alloc(32, 7).toString('base64url')
const { createHash } = await import('node:crypto')
const creation = (o: Record<string, unknown> = {}) => ({
  stateHash: createHash('sha256').update(STATE).digest('hex'), actor: 'alice', ownerId: 77, expiresAt: T0 + 60_000, replace: false, ...o,
})
const pendingRecord = (o: Record<string, unknown> = {}) => ({
  ciphertext: 'CIPHER', github: { ...APP, id: 202, slug: 'daedalus-new', htmlUrl: 'https://github.com/apps/daedalus-new' },
  at: '2026-01-01T00:00:00.000Z', reason: 'refused before', replace: false, priorAppId: null, ...o,
})
const world = (o: Partial<World> = {}): World => ({
  now: T0, seed: 7, store: {}, site: site(), identityHostname: 'cp.example.org', blocker: null,
  owner: { ok: true, value: { id: 77, login: 'acme', type: 'User' } },
  conversion: { body: conversionBody() }, seal: { ok: true, value: 'CIPHER' }, apply: { ok: true, id: 'apply-1' },
  installation: installation(), others: [], desired: { trustedAccounts: [{ login: 'friend', id: 5 }], app: APP },
  user: { status: 200, body: { login: 'Someone', id: 88 } }, gate: { ok: true, value: 'alice' },
  ...o,
})

const out: unknown[] = []
function ctxOf() {
  return {
    site: { owner: 'acme', baseDomain: 'fallback.example' },
    store: {
      async read(key: string, guard: (v: unknown) => boolean) {
        if (f().storeThrows) throw new Error('store down')
        const v = f().store[key]
        return guard(v) ? structuredClone(v) : undefined
      },
      async write(key: string, value: unknown) { f().calls.push({ write: key }); f().store[key] = structuredClone(value) },
      async delete(key: string) { f().calls.push({ delete: key }); delete f().store[key] },
    },
  }
}
async function rec(op: string, name: string, w: World, args: unknown, fn: () => Promise<unknown>) {
  g.__gh = { ...structuredClone(w), calls: [] }
  logged.length = 0
  let value: unknown
  try {
    value = { ok: await fn() }
  } catch (e) {
    value = { threw: (e as Error).message }
  }
  // The pem is written armoured, like the world.
  const fix = (v: unknown) => JSON.parse(armour(JSON.stringify(v ?? null)))
  out.push({
    op, case: name,
    input: fix({ world: w, args }),
    output: fix({ value, calls: f().calls, store: f().store, log: logged }),
  })
}

// ── status ─────────────────────────────────────────────────────────────────
for (const [name, w] of [
  ['nothing', world({ installation: NO_INSTALLATION })],
  ['no site', world({ site: null, installation: NO_INSTALLATION })],
  ['created', world({ site: site({ github: { trustedAccounts: [], app: APP } }), installation: NO_INSTALLATION })],
  ['installed', world({ site: site({ github: { trustedAccounts: [], app: APP } }) })],
  ['installed elsewhere', world({ site: site({ github: { trustedAccounts: [], app: APP } }), installation: installation({ account: { login: 'other', id: 9 } }) })],
  ['installation in error', world({ site: site({ github: { trustedAccounts: [], app: APP } }), installation: installation({ state: 'error', token: null }) })],
  ['stale, no token', world({ installation: { ...installation({ token: '' }), stale: true } })],
  ['pending', world({ store: { 'github.app.pendingApply': pendingRecord() } })],
  ['pending malformed', world({ store: { 'github.app.pendingApply': { ciphertext: 1 } } })],
  ['store unreadable', world({ storeThrows: true })],
  ['odd base domain', world({ site: site({ identity: { baseDomain: 'Ünïcode-Very-Long-Label-That-Goes-On-And-On.example' } }) })],
  ['empty base domain', world({ site: site({ identity: { baseDomain: '' } }) })],
] as const) {
  await rec('status', name, w, null, () => gh.githubAppStatus(ctxOf() as never))
}

// ── start ──────────────────────────────────────────────────────────────────
for (const [name, w, args] of [
  ['starts', world(), { name: ' daedalus-example ' }],
  ['empty name', world(), { name: '  ' }],
  ['long name', world(), { name: 'x'.repeat(35) }],
  ['bad name', world(), { name: '-bad' }],
  ['unicode name', world(), { name: 'dédalo' }],
  ['pending', world({ store: { 'github.app.pendingApply': pendingRecord() } }), { name: 'n' }],
  ['blocked', world({ blocker: 'Apply is busy.' }), { name: 'n' }],
  ['no site', world({ site: null }), { name: 'n' }],
  ['has an app', world({ site: site({ github: { trustedAccounts: [], app: APP } }) }), { name: 'n' }],
  ['replaces', world({ site: site({ github: { trustedAccounts: [], app: APP } }) }), { name: 'n', replace: true }],
  ['identity fallback', world({ site: site({ identity: { controlPlane: '' } }) }), { name: 'n' }],
  ['no control plane', world({ site: site({ identity: { controlPlane: '' } }), identityHostname: null }), { name: 'n' }],
  ['owner silent', world({ owner: { ok: false, reason: { status: null, error: 'timeout' } } }), { name: 'n' }],
  ['owner missing', world({ owner: { ok: false, reason: { status: 404, error: null } } }), { name: 'n' }],
  ['owner 500', world({ owner: { ok: false, reason: { status: 500, error: null } } }), { name: 'n' }],
  ['owner without id', world({ owner: { ok: true, value: { login: 'acme', type: 'User' } } }), { name: 'n' }],
  ['owner other login', world({ owner: { ok: true, value: { id: 1, login: 'evil', type: 'User' } } }), { name: 'n' }],
  ['organization', world({ owner: { ok: true, value: { id: 77, login: 'ACME', type: 'Organization' } } }), { name: 'n' }],
] as const) {
  await rec('start', name, w, args, () => gh.startAppCreation(ctxOf() as never, 'alice', args))
}

// ── the callback (finish whole) ────────────────────────────────────────────
const q = (o: Record<string, string>) => new URLSearchParams(o).toString()
const started = (o: Partial<World> = {}) => world({ store: { 'github.app.creation': creation() }, ...o })
for (const [name, w, query] of [
  ['creates', started(), q({ code: 'abc123code', state: STATE })],
  ['no identity', started({ gate: { ok: false, reason: 'none' } }), q({ code: 'abc123code', state: STATE })],
  ['no record', world(), q({ code: 'abc123code', state: STATE })],
  ['wrong state', started(), q({ code: 'abc123code', state: 'nope-nope-nope' })],
  ['empty state', started(), q({ code: 'abc123code' })],
  ['other actor', started({ gate: { ok: true, value: 'mallory' } }), q({ code: 'abc123code', state: STATE })],
  ['expired', started({ now: T0 + 60_000 }), q({ code: 'abc123code', state: STATE })],
  ['bad code', started(), q({ code: 'a b', state: STATE })],
  ['already created', started({ site: site({ github: { trustedAccounts: [], app: APP } }) }), q({ code: 'abc123code', state: STATE })],
  ['replace', world({ store: { 'github.app.creation': creation({ replace: true }) }, site: site({ github: { trustedAccounts: [], app: APP } }) }), q({ code: 'abc123code', state: STATE })],
  ['conversion 422', started({ conversion: { status: 422 } }), q({ code: 'abc123code', state: STATE })],
  ['conversion timeout', started({ conversion: { timeout: true } }), q({ code: 'abc123code', state: STATE })],
  ['conversion unreadable', started({ conversion: { unreadable: true } }), q({ code: 'abc123code', state: STATE })],
  ['conversion missing field', started({ conversion: { body: conversionBody({ client_secret: 5 }) } }), q({ code: 'abc123code', state: STATE })],
  ['conversion bad slug', started({ conversion: { body: conversionBody({ slug: 'Bad' }) } }), q({ code: 'abc123code', state: STATE })],
  ['grant differs', started({ conversion: { body: conversionBody({ permissions: { contents: 'write', metadata: 'read', n: 1, o: null } }) } }), q({ code: 'abc123code', state: STATE })],
  ['events differ', started({ conversion: { body: conversionBody({ events: ['push', 'push', 'issues'] }) } }), q({ code: 'abc123code', state: STATE })],
  ['no events', started({ conversion: { body: conversionBody({ events: 'push' }) } }), q({ code: 'abc123code', state: STATE })],
  ['owner mismatch', started({ conversion: { body: conversionBody({ owner: { id: 78, login: 'other' } }) } }), q({ code: 'abc123code', state: STATE })],
  ['short key', started({ conversion: { body: conversionBody({ pem: SHORT }) } }), q({ code: 'abc123code', state: STATE })],
  ['seal fails', started({ seal: { ok: false, reason: 'the vault key is missing' } }), q({ code: 'abc123code', state: STATE })],
  ['apply refused', started({ apply: { ok: false, reason: 'Another Apply is running.' } }), q({ code: 'abc123code', state: STATE })],
  ['apply throws', started({ apply: 'throw' }), q({ code: 'abc123code', state: STATE })],
  ['app appeared since', world({ store: { 'github.app.creation': creation({ replace: true }) }, site: site({ github: { trustedAccounts: [], app: APP } }), apply: { ok: true, id: 'x' } }), q({ code: 'abc123code', state: STATE })],
] as const) {
  await rec('callback', name, w, query, async () => {
    const res = await gh.githubCallback(ctxOf() as never, new Request(`https://cp.example.org/settings/github/callback?${query}`))
    return { status: res.status, location: res.headers.get('location') }
  })
}

// ── retry, discard, paste ──────────────────────────────────────────────────
for (const [name, w] of [
  ['nothing waiting', world()],
  ['applies', world({ store: { 'github.app.pendingApply': pendingRecord() } })],
  ['refused again', world({ store: { 'github.app.pendingApply': pendingRecord() }, apply: { ok: false, reason: 'still busy' } })],
  ['site moved on', world({ store: { 'github.app.pendingApply': pendingRecord() }, site: site({ github: { trustedAccounts: [], app: APP } }) })],
  ['site gone', world({ store: { 'github.app.pendingApply': pendingRecord({ priorAppId: 101 }) } })],
  ['no site', world({ store: { 'github.app.pendingApply': pendingRecord() }, site: null })],
] as const) {
  await rec('retry', name, w, null, () => gh.retryPendingApply(ctxOf() as never, 'alice'))
}
for (const [name, w] of [
  ['nothing waiting', world()],
  ['discards', world({ store: { 'github.app.pendingApply': pendingRecord() } })],
] as const) {
  await rec('discard', name, w, null, () => gh.discardPendingApply(ctxOf() as never, 'alice'))
}
const withApp = (o: Partial<World> = {}) => world({ site: site({ github: { trustedAccounts: [], app: APP } }), ...o })
const key = (o: Record<string, string> = {}) => ({ pem: KEY, webhookSecret: 'new-whsec', clientSecret: 'new-csec', ...o })
for (const [name, w, args] of [
  ['pastes', withApp(), key({ pem: `  ${KEY.replaceAll('\n', '\r\n  ')}  ` })],
  ['no app', world(), key()],
  ['pending', withApp({ store: { 'github.app.pendingApply': pendingRecord() } }), key()],
  ['empty key', withApp(), key({ pem: ' ' })],
  ['too long', withApp(), key({ pem: 'x'.repeat(16_385) })],
  ['no armour', withApp(), key({ pem: 'abc' })],
  ['bad body', withApp(), key({ pem: '-----BEGIN RSA PRIVATE KEY-----\nnot*base64\n-----END RSA PRIVATE KEY-----' })],
  ['empty body', withApp(), key({ pem: '-----BEGIN RSA PRIVATE KEY-----\n-----END RSA PRIVATE KEY-----' })],
  ['not a key', withApp(), key({ pem: '-----BEGIN RSA PRIVATE KEY-----\nAAAA\n-----END RSA PRIVATE KEY-----' })],
  ['short key', withApp(), key({ pem: SHORT })],
  ['empty secret', withApp(), key({ webhookSecret: '' })],
  ['spaced secret', withApp(), key({ clientSecret: ' x' })],
  ['long secret', withApp(), key({ clientSecret: 'x'.repeat(257) })],
  ['seal fails', withApp({ seal: { ok: false, reason: 'no vault key' } }), key()],
  ['apply refused', withApp({ apply: { ok: false, reason: 'busy' } }), key()],
  ['apply throws', withApp({ apply: 'throw' }), key()],
] as const) {
  await rec('paste', name, w, args, () => gh.pasteAppKey(ctxOf() as never, 'alice', args))
}

// ── trusted accounts ───────────────────────────────────────────────────────
const other = (id: number, account: unknown) => ({ ...installation().data, installationId: id, account })
for (const [name, w, id] of [
  ['trusts', world({ others: [other(31, { login: 'pal', id: 31 })] }), 31],
  ['unknown', world({ others: [other(31, { login: 'pal', id: 31 })] }), 32],
  ['no account', world({ others: [other(31, null)] }), 31],
  ['already', world({ others: [other(31, { login: 'friend', id: 5 })] }), 31],
  ['empty draft', world({ others: [other(31, { login: 'pal', id: 31 })], desired: null }), 31],
] as const) {
  await rec('trust_installation', name, w, id, () => trust.trustInstallation(ctxOf() as never, id))
}
for (const [name, w, id] of [
  ['untrusts', world(), 5],
  ['not trusted', world(), 6],
] as const) {
  await rec('untrust_account', name, w, id, () => trust.untrustAccount(ctxOf() as never, id))
}
for (const [name, w, login] of [
  ['trusts', world(), ' @Someone '],
  ['bad login', world(), 'not a login'],
  ['long login', world(), 'a'.repeat(40)],
  ['missing', world({ user: { status: 404, body: null } }), 'ghost'],
  ['silent', world({ user: { status: 0, body: null } }), 'ghost'],
  ['no body', world({ user: { status: 200, body: null } }), 'ghost'],
  ['not an account', world({ user: { status: 200, body: { login: 5 } } }), 'ghost'],
  ['already', world({ user: { status: 200, body: { login: 'friend', id: 5 } } }), 'friend'],
  ['owns the app', world({ user: { status: 200, body: { login: 'acme', id: 77 } } }), 'acme'],
  ['bad answer login', world({ user: { status: 200, body: { login: 'bad login', id: 9 } } }), 'ghost'],
] as const) {
  await rec('trust_account', name, w, login, () => trust.trustAccount(ctxOf() as never, login))
}

process.stdout.write('[\n' + out.map((x) => JSON.stringify(x)).join(',\n') + '\n]\n')
