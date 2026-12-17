// Records what Node's real TypeScript answers for each deploy-platform
// decision, on synthetic inputs, into exchanges.json: [{op, case, input,
// output}]. Run by record.sh in a throwaway node:24 with no network; the
// Rust replay (deploy/tests/replay.rs) feeds each input to the Rust and
// compares. No secret, address or real repository appears: the webhook
// secret below is a made-up constant and is not written to the file.
//
// The webhook route is run whole (handleGithubWebhook) with its storage and
// GitHub reads replaced by an in-memory fake (registerHooks below): what is
// recorded is the route's own order of refusals, plans, bodies and outcomes.
import { createHash, createHmac } from 'node:crypto'
import { mkdtempSync, writeFileSync } from 'node:fs'
import { registerHooks } from 'node:module'

const SECRET = 'synthetic-webhook-secret'

// The route logs each outcome with console.info: kept (the outcome is part of
// what is compared) and off stdout, which carries the JSON.
const logged: string[] = []
console.info = (...a: unknown[]) => void logged.push(a.join(" "))
console.log = console.info

// ── the fake behind the webhook's dynamic imports ───────────────────────────
type Fake = {
  identity: { ownerId: number; owner: string } | null
  installationId: number | null
  apps: { name: string; app: Record<string, unknown> }[]
  link: Record<string, number>
  builds: Record<string, unknown>[]
  deliveries: Record<string, { event: string; action: string | null; outcome: string }>
  minted: number
  woke: number
  refreshed: number
}
const g = globalThis as unknown as { __fake: Fake }
const mock = (code: string) => ({
  shortCircuit: true,
  url: 'data:text/javascript,' + encodeURIComponent(`const f = () => globalThis.__fake;\n${code}`),
})
const MOCKS: Record<string, string> = {
  '/lib/repo/pool': 'export const transaction = async (fn) => fn({})',
  '/lib/repo/github-deliveries': `
    export async function recordDelivery(_tx, d) {
      if (f().deliveries[d.id]) return false
      f().deliveries[d.id] = { event: d.event, action: d.action ?? null, outcome: d.outcome }
      return true
    }
    export async function setDeliveryOutcome(_tx, id, outcome) { f().deliveries[id].outcome = outcome }`,
  '/lib/repo/builds': `
    const active = ['cloning', 'detecting', 'checking', 'building', 'publishing']
    export async function activeBuilds() { return f().builds.filter((b) => active.includes(b.state)) }
    export async function latestSucceeded(appId, lane = 'main', publish) {
      return f().builds
        .filter((b) => b.appId === appId && b.lane === lane && b.state === 'succeeded' && (publish === undefined || b.publish === publish))
        .sort((a, b) => b.createdAt - a.createdAt)[0]
    }
    export async function insertOrSupersedeQueued(input) {
      const lane = input.lane ?? 'main'
      const inLane = (b) => b.appId === input.appId && b.lane === lane && b.state === 'queued'
      const waiting = f().builds.find(inLane)
      if (waiting && waiting.sha === input.sha) return { row: waiting, superseded: [], alreadyQueued: true }
      const superseded = f().builds.filter(inLane)
      for (const b of superseded) { b.state = 'superseded'; b.phase = 'superseded by ' + input.sha.slice(0, 7) }
      const id = '00000000-0000-4000-8000-' + String(++f().minted).padStart(12, '0')
      const row = { id, appId: input.appId, lane, sha: input.sha, state: 'queued', phase: '', publish: input.publish ?? 'live',
        requestedBy: input.requestedBy, actor: input.actor ?? null, deliveryId: input.deliveryId ?? null, createdAt: 2e12 }
      f().builds.push(row)
      return { row, superseded, alreadyQueued: false }
    }`,
  '/core/github-app': `
    export async function appIdentity() { return f().identity }
    export async function installationState() {
      const id = f().installationId
      return id === null ? { available: false } : { available: true, data: { installationId: id } }
    }
    export async function requestTokenRefresh() { f().refreshed++ }`,
  '/lib/repo/apps': `
    export async function appForRepository(id, name) {
      const pinned = f().apps.filter((a) => a.app.githubRepoId === id).sort((a, b) => a.name < b.name ? -1 : 1)[0]
      if (pinned) return { name: pinned.name, ...pinned.app }
      const named = f().apps.find((a) => a.name === name.toLowerCase())
      return named ? { name: named.name, ...named.app } : undefined
    }
    export async function listAppsLight() { return f().apps.map((a) => ({ name: a.name, githubRepoId: a.app.githubRepoId })) }`,
  '/core/builds/link': `
    export async function linkAppRepo(_deps, app) {
      const id = f().link[app.name]
      return id === undefined ? { ok: false, error: 'not found' } : { ok: true, value: { repoId: id } }
    }`,
  '/core/builds/scheduler': 'export function wakeScheduler() { f().woke++ }',
}
registerHooks({
  resolve(specifier, context, next) {
    for (const [suffix, code] of Object.entries(MOCKS)) {
      if (specifier.endsWith(suffix) || specifier.endsWith(suffix + '.ts')) return mock(code)
    }
    return next(specifier, context)
  },
})

const A = '/w/app/src/'
const { classifyPush, checkRunOutput } = await import(A + 'lib/github-app.ts')
const { routePush, alreadyHandled, eventKind, repoMove, repoMoveNote } = await import(
  A + 'lib/webhook-routing.ts'
)
const { enqueue, nextToRun, reconcile } = await import(A + 'lib/build-queue.ts')
const { planDispatch } = await import(A + 'lib/build-dispatch.ts')
const { buildRequestDecoder, buildStatusDecoder, serializeBuildRequest, tailFromBytes } =
  await import(A + 'lib/builds.ts')
const { validateAppPatch, validateNewApp, normalizeAuthHealthPath } = await import(
  A + 'lib/apps/validate.ts'
)
const { secretKeyError } = await import(A + 'lib/apps/secret-keys.ts')
const { validateBuildSettings } = await import(A + 'lib/build-settings.ts')
const { bytes, ms } = await import(A + 'lib/format.ts')
const { handleGithubWebhook } = await import(A + 'routes/api.github.webhook.ts')

// ── helpers ──────────────────────────────────────────────────────────────────
const out: { op: string; case: string; input: unknown; output: unknown }[] = []
const TIME_KEYS = new Set(['createdAt', 'startedAt', 'updatedAt', 'at'])

/** Dates become milliseconds, recursively, so both sides speak numbers. */
function plain(v: unknown): unknown {
  if (v instanceof Date) return v.getTime()
  if (Array.isArray(v)) return v.map(plain)
  if (v !== null && typeof v === 'object') {
    return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, plain(x)]))
  }
  return v
}
/** Row times arrive as milliseconds; the TypeScript wants Dates. */
function dated<T>(v: T): T {
  if (Array.isArray(v)) return v.map(dated) as T
  if (v !== null && typeof v === 'object') {
    return Object.fromEntries(
      Object.entries(v).map(([k, x]) => [
        k,
        TIME_KEYS.has(k) && typeof x === 'number' ? new Date(x) : dated(x),
      ]),
    ) as T
  }
  return v
}
async function rec(op: string, name: string, input: unknown, fn: () => unknown) {
  let output: unknown
  try {
    output = { ok: plain(await fn()) }
  } catch (e) {
    output = { error: (e as Error).message }
  }
  out.push({ op, case: name, input, output })
}

const SHA = (c: string) => c.repeat(40)
const T0 = 1_780_000_000_000
const row = (o: Record<string, unknown>) => ({
  id: 'b0000000-0000-4000-8000-000000000001',
  appId: 'a1',
  app: 'widget',
  lane: 'main',
  prNumber: null,
  sha: SHA('a'),
  strategy: 'auto',
  resolvedStrategy: null,
  publish: 'live',
  requestedBy: 'webhook',
  actor: null,
  deliveryId: null,
  state: 'queued',
  phase: '',
  error: null,
  detected: null,
  warnings: null,
  facts: null,
  checks: null,
  digest: null,
  imageRef: null,
  sizeBytes: null,
  timings: {},
  checkRunId: null,
  deploymentId: null,
  reported: false,
  createdAt: T0,
  startedAt: null,
  updatedAt: T0,
  ...o,
})
const bid = (n: number) => `b0000000-0000-4000-8000-${String(n).padStart(12, '0')}`

// ── push classification and routing ─────────────────────────────────────────
const push = (o: Record<string, unknown> = {}, repo: Record<string, unknown> = {}) => ({
  ref: 'refs/heads/main',
  before: SHA('1'),
  after: SHA('2'),
  deleted: false,
  forced: false,
  repository: {
    id: 4242,
    name: 'widget',
    full_name: 'acme/widget',
    default_branch: 'main',
    fork: false,
    owner: { id: 77, login: 'acme' },
    ...repo,
  },
  installation: { id: 9001 },
  head_commit: { id: SHA('2'), message: 'm', author: { name: 'n' } },
  sender: { login: 'someone' },
  ...o,
})
const app = (o: Record<string, unknown> = {}) => ({
  id: 'a1',
  githubRepoId: 4242,
  buildOnBox: true,
  managedInNix: false,
  sourceMode: 'registry',
  buildStrategy: 'auto',
  buildPublish: 'live',
  ...o,
})
const ctx = { ownerId: 77, installationId: 9001 }
const pushCases: [string, unknown, unknown][] = [
  ['builds', push(), { ...ctx, app: app() }],
  ['deleted', push({ deleted: true }), { ...ctx, app: app() }],
  ['tag', push({ ref: 'refs/tags/v1' }), { ...ctx, app: app() }],
  ['other branch', push({ ref: 'refs/heads/dev' }), { ...ctx, app: app() }],
  ['zero sha', push({ after: SHA('0') }), { ...ctx, app: app() }],
  ['bad sha', push({ after: 'XYZ' }), { ...ctx, app: app() }],
  ['upper-case sha', push({ after: SHA('A') }), { ...ctx, app: app() }],
  ['owner mismatch', push({}, { owner: { id: 78, login: 'x' } }), { ...ctx, app: app() }],
  ['fork', push({}, { fork: true }), { ...ctx, app: app() }],
  ['installation mismatch', push({ installation: { id: 1 } }), { ...ctx, app: app() }],
  ['installation unknown', push({ installation: null }), { ownerId: 77, installationId: null, app: app() }],
  ['no app', push(), { ...ctx, app: null }],
  ['not pinned', push(), { ...ctx, app: app({ githubRepoId: null }) }],
  ['pinned elsewhere', push(), { ...ctx, app: app({ githubRepoId: 5 }) }],
  ['box builds off', push(), { ...ctx, app: app({ buildOnBox: false }) }],
  ['managed in nix', push(), { ...ctx, app: app({ managedInNix: true }) }],
  ['local mode', push(), { ...ctx, app: app({ sourceMode: 'local' }) }],
  ['bad strategy', push(), { ...ctx, app: app({ buildStrategy: 'nope' }) }],
  ['candidate', push({ sender: null }), { ...ctx, app: app({ buildPublish: 'candidate' }) }],
]
for (const [name, event, c] of pushCases) {
  await rec('push.classify', name, { event, ctx: c }, () => classifyPush(event, c))
  await rec('push.route', name, { event, ctx: c }, () => routePush(event, c))
}
const intent = { appId: 'a1', lane: 'main', sha: SHA('2') }
for (const [name, lane] of [
  ['fresh', { active: [], lastSucceededSha: null }],
  ['running', { active: [{ appId: 'a1', lane: 'main', sha: SHA('2') }], lastSucceededSha: null }],
  ['running elsewhere', { active: [{ appId: 'a2', lane: 'main', sha: SHA('2') }], lastSucceededSha: null }],
  ['built', { active: [], lastSucceededSha: SHA('2') }],
] as const) {
  await rec('push.already_handled', name, { intent, lane }, () => alreadyHandled(intent, lane))
}
for (const ev of ['ping', 'installation', 'installation_repositories', 'repository', 'push', 'workflow_job', 'issues']) {
  await rec('push.event_kind', ev, ev, () => eventKind(ev))
}
for (const [ev, action] of [['repository', 'renamed'], ['repository', 'edited'], ['installation_repositories', 'removed'], ['installation', 'deleted'], ['push', null]] as const) {
  await rec('push.repo_move', `${ev} ${action}`, { event: ev, action }, () => {
    const m = repoMove(ev, action)
    return { move: m, note: m === null ? null : repoMoveNote(m, ['widget', 'gadget']) }
  })
}

// ── the queue ───────────────────────────────────────────────────────────────
const req = (o: Record<string, unknown> = {}) => ({
  id: bid(99),
  appId: 'a1',
  app: 'widget',
  lane: 'main',
  prNumber: null,
  sha: SHA('c'),
  strategy: 'auto',
  publish: 'live',
  requestedBy: 'webhook',
  actor: 'someone',
  deliveryId: null,
  at: T0 + 5000,
  ...o,
})
const enqueueCases: [string, unknown[], unknown][] = [
  ['empty lane', [], req()],
  ['supersedes the waiting row', [row({ sha: SHA('b') })], req()],
  ['same sha queued', [row({ sha: SHA('c') })], req()],
  ['same sha running', [row({ sha: SHA('c'), state: 'building' })], req()],
  ['already built', [row({ sha: SHA('c'), state: 'succeeded' })], req()],
  ['built again when forced', [row({ sha: SHA('c'), state: 'succeeded' })], req({ force: true, requestedBy: 'operator' })],
  ['built as candidate only', [row({ sha: SHA('c'), state: 'succeeded', publish: 'candidate' })], req()],
  ['older success, newer failure', [row({ sha: SHA('c'), state: 'succeeded', createdAt: T0 - 10 }), row({ id: bid(2), sha: SHA('d'), state: 'succeeded', createdAt: T0 })], req()],
  ['sweep after a failure', [row({ sha: SHA('c'), state: 'failed', error: 'build failed' })], req({ requestedBy: 'sweep' })],
  ['sweep after one interruption', [row({ sha: SHA('c'), state: 'failed', error: 'interrupted' })], req({ requestedBy: 'sweep' })],
  ['sweep after two interruptions', [row({ sha: SHA('c'), state: 'failed', error: 'interrupted' }), row({ id: bid(2), sha: SHA('c'), state: 'failed', error: 'timed out', createdAt: T0 + 1 })], req({ requestedBy: 'sweep' })],
  ['other lane untouched', [row({ sha: SHA('b'), lane: 'pr', prNumber: 3 })], req()],
]
for (const [name, rows, r] of enqueueCases) {
  await rec('queue.enqueue', name, { rows, req: r }, () => enqueue(dated(rows), dated(r)))
}
const nextCases: [string, unknown[], string[], boolean][] = [
  ['nothing', [], ['widget'], false],
  ['oldest first', [row({ id: bid(2), createdAt: T0 + 1 }), row({ id: bid(1), app: 'widget', createdAt: T0 })], ['widget'], false],
  ['main before pr', [row({ id: bid(1), lane: 'pr', prNumber: 1, createdAt: T0 - 9 }), row({ id: bid(2) })], ['widget'], false],
  ['not registered is held', [row({ app: 'gadget', appId: 'a2' }), row({ id: bid(2), createdAt: T0 + 1 })], ['widget'], false],
  ['in flight', [row({})], ['widget'], true],
  ['tie broken by id', [row({ id: bid(5) }), row({ id: bid(3) })], ['widget'], false],
]
for (const [name, rows, inManifest, inFlight] of nextCases) {
  await rec('queue.next_to_run', name, { rows, inManifest, inFlight }, () =>
    nextToRun(dated(rows) as never, { inManifest: new Set(inManifest), inFlight }),
  )
}
const status = (o: Record<string, unknown> = {}) => ({
  version: 1,
  id: bid(1),
  app: 'widget',
  sha: SHA('a'),
  state: 'building',
  phase: 'building image',
  updatedAt: new Date(T0 + 60_000).toISOString(),
  ...o,
})
const reconcileCases: [string, unknown[], unknown, number][] = [
  ['no status', [row({ state: 'cloning', startedAt: T0 })], null, T0 + 1000],
  ['status moves it on', [row({ state: 'cloning', startedAt: T0 })], status(), T0 + 61_000],
  ['succeeded with facts', [row({ state: 'publishing', startedAt: T0 })], status({ state: 'succeeded', phase: 'done', digest: 'sha256:' + 'f'.repeat(64), imageRef: 'registry.example/widget@sha256:' + 'f'.repeat(64), sizeBytes: 123456789, timings: { build: 61000 }, checks: { ran: ['typecheck'], failed: null } }), T0 + 70_000],
  ['failed with a secret-looking error', [row({ state: 'building', startedAt: T0 })], status({ state: 'failed', error: 'token=ghp_' + 'x'.repeat(36) + ' rejected\nsecond line' }), T0 + 70_000],
  ['other build ignored', [row({ state: 'building', startedAt: T0 })], status({ id: bid(7) }), T0 + 70_000],
  ['hard cap', [row({ state: 'building', startedAt: T0 })], null, T0 + 101 * 60_000],
  ['superseded with a tip', [row({ state: 'cloning', startedAt: T0 })], status({ state: 'superseded', tip: SHA('e') }), T0 + 70_000],
  ['host overturns interrupted', [row({ state: 'failed', error: 'interrupted', startedAt: T0, reported: true })], status({ state: 'succeeded' }), T0 + 70_000],
  ['stale status', [row({ state: 'cloning', startedAt: T0 + 120_000 })], status({ updatedAt: new Date(T0).toISOString() }), T0 + 130_000],
]
for (const [name, rows, st, now] of reconcileCases) {
  await rec('queue.reconcile', name, { rows, status: st, now }, () =>
    reconcile(dated(rows) as never, st === null ? null : buildStatusDecoder(st, ''), now),
  )
}

// ── dispatch ────────────────────────────────────────────────────────────────
const facts = (o: Record<string, unknown> = {}) => ({
  id: 'a1',
  name: 'widget',
  buildOnBox: true,
  githubRepoId: 4242,
  buildStrategy: 'auto',
  buildPublish: 'live',
  railpackEnv: {},
  ...o,
})
const dispatchCases: [string, unknown[], Record<string, unknown>, string[] | null, boolean][] = [
  ['runs the next', [row({})], { widget: facts() }, ['widget'], true],
  ['box builds off', [row({})], { widget: facts({ buildOnBox: false }) }, ['widget'], true],
  ['app gone', [row({})], {}, ['widget'], true],
  ['not installed', [row({})], { widget: facts() }, ['widget'], false],
  ['unpinned is held', [row({})], { widget: facts({ githubRepoId: null }) }, ['widget'], true],
  ['in flight', [row({})], { widget: facts() }, null, true],
  ['not queued skipped', [row({ state: 'building' })], { widget: facts() }, ['widget'], true],
]
for (const [name, queued, apps, inManifest, installed] of dispatchCases) {
  await rec('dispatch.plan', name, { queued, apps, inManifest, installed }, () =>
    planDispatch(dated(queued) as never, new Map(Object.entries(apps)) as never, {
      inManifest: inManifest === null ? null : new Set(inManifest),
      installed,
    }),
  )
}

// ── the build request and status wire ───────────────────────────────────────
const request = (o: Record<string, unknown> = {}) => ({
  version: 1,
  id: bid(1),
  app: 'widget',
  sha: SHA('a'),
  repoId: 4242,
  strategy: 'railpack',
  publish: 'live',
  requestedBy: 'operator',
  at: new Date(T0).toISOString(),
  buildEnv: { railpack: { RAILPACK_NODE_VERSION: '24', RAILPACK_SPA_OUTPUT_DIR: 'dist' } },
  ...o,
})
const requestCases: [string, unknown][] = [
  ['valid', request()],
  ['version 2', request({ version: 2 })],
  ['version null', request({ version: null })],
  ['bad id', request({ id: 'x' })],
  ['bad app', request({ app: 'Widget' })],
  ['short sha', request({ sha: 'abc' })],
  ['repo id string', request({ repoId: '4242' })],
  ['repo id fraction', request({ repoId: 1.5 })],
  ['unknown strategy', request({ strategy: 'nix' })],
  ['bad knob name', request({ buildEnv: { railpack: { RAILPACK_BOGUS: 'x' } } })],
  ['non-railpack name', request({ buildEnv: { railpack: { PATH: '/x' } } })],
  ['bad node version', request({ buildEnv: { railpack: { RAILPACK_NODE_VERSION: 'latest; rm' } } })],
  ['apt packages', request({ buildEnv: { railpack: { RAILPACK_DEPLOY_APT_PACKAGES: 'curl ffmpeg' } } })],
  ['bad apt package', request({ buildEnv: { railpack: { RAILPACK_DEPLOY_APT_PACKAGES: 'curl;ls' } } })],
  ['flag knob', request({ buildEnv: { railpack: { RAILPACK_NO_SPA: 'true' } } })],
  ['missing buildEnv', request({ buildEnv: undefined })],
  ['not an object', [1, 2]],
]
for (const [name, r] of requestCases) {
  await rec('builds.request', name, r, () => serializeBuildRequest(buildRequestDecoder(r, '')))
}
const statusCases: [string, unknown][] = [
  ['minimal', status()],
  ['full', status({ strategy: 'railpack', tip: SHA('b'), digest: 'sha256:x', imageRef: 'r/x', sizeBytes: 5, pinned: true, candidate: true, detected: { info: 1 }, repo: { a: 1 }, image: {}, build: {}, checks: { ran: ['lint'] }, error: 'boom', timings: { a: 1.5 } })],
  ['bad state', status({ state: 'exploded' })],
  ['bad tip', status({ tip: 'abc' })],
  ['timings not numbers', status({ timings: { a: 'x' } })],
  ['no updatedAt', status({ updatedAt: undefined })],
  ['redacted error', status({ error: 'Authorization: Bearer abcdefghijklmnopqrstuvwxyz0123456789' })],
]
for (const [name, s] of statusCases) {
  await rec('builds.status', name, s, () => buildStatusDecoder(s, ''))
}
for (const [name, text, cut] of [
  ['whole', 'line one\nline two\n', false],
  ['cut at start', 'partial\nline two\nline three\n', true],
  ['one partial line', 'partial only', true],
  ['multi-byte', 'été', false],
] as const) {
  await rec('builds.tail', name, { text, cut }, () => tailFromBytes(new TextEncoder().encode(text), cut))
}

// ── the registry's validators ───────────────────────────────────────────────
const patchCases: [string, Record<string, unknown>][] = [
  ['columns in order', { stage: 'live', image: null, postgres: true, limitCpus: 1.5, limitMemoryMb: 512 }],
  ['bad stage', { stage: 'gone' }],
  ['bad auth mode', { authMode: 'magic' }],
  ['string or null', { hostname: 5 }],
  ['boolean', { mail: 'yes' }],
  ['cpus zero', { limitCpus: 0 }],
  ['memory fraction', { limitMemoryMb: 1.5 }],
  ['not editable', { name: 'x' }],
  ['tasks', { tasks: [{ id: 'nightly', command: ['node', 'job.js'], schedule: '*-*-* 03:17:00', enabled: true, timeoutSec: 600 }] }],
  ['tasks not array', { tasks: {} }],
  ['task shell line', { tasks: [{ id: 'nightly', command: 'node job.js', schedule: 'daily', enabled: true }] }],
  ['task bad schedule', { tasks: [{ id: 'nightly', command: ['x'], schedule: 'every tuesday', enabled: true, timeoutSec: 60 }] }],
  ['env', { env: [{ key: 'FEATURE_X', value: 'on' }] }],
  ['env platform key', { env: [{ key: 'DATABASE_URL', value: 'x' }] }],
  ['env lower-case key', { env: [{ key: 'feature', value: 'x' }] }],
]
for (const [name, p] of patchCases) {
  await rec('registry.validate_app_patch', name, p, () => validateAppPatch(p))
}
const newApp = (o: Record<string, unknown> = {}) => ({
  name: 'widget',
  description: 'A widget',
  postgres: true,
  objectStorage: false,
  litellm: false,
  prometheus: false,
  image: null,
  hostname: null,
  stage: 'lab',
  ...o,
})
for (const [name, n] of [
  ['valid', newApp()],
  ['description not string', newApp({ description: 1 })],
  ['stage live refused', newApp({ stage: 'live' })],
  ['hostname number', newApp({ hostname: 3 })],
  ['bad name', newApp({ name: 'Bad Name' })],
] as const) {
  await rec('registry.validate_new_app', name, n, () => validateNewApp(n))
}
for (const k of ['API_KEY', 'api_key', '', 'DATABASE_URL', 'S3_BUCKET', 5, null, 'A'.repeat(200)]) {
  await rec('registry.secret_key_error', String(k).slice(0, 20), k, () => secretKeyError(k))
}
for (const p of ['', '  ', '/health', 'health', ' /api/health ', 'http://x/']) {
  await rec('registry.auth_health_path', p, p, () => normalizeAuthHealthPath(p))
}
for (const [name, s] of [
  ['valid', { app: 'widget', buildOnBox: true, buildStrategy: 'railpack', buildPublish: 'candidate', railpackEnv: { RAILPACK_NODE_VERSION: '22' } }],
  ['not an object', 'x'],
  ['bad app', { app: 'Widget' }],
  ['hyphen app on box', { app: 'my-app', buildOnBox: true }],
  ['bad strategy', { app: 'widget', buildStrategy: 'x' }],
  ['bad env', { app: 'widget', railpackEnv: { RAILPACK_BOGUS: '1' } }],
  ['unknown key', { app: 'widget', other: 1 }],
] as const) {
  await rec('registry.validate_build_settings', name, s, () => validateBuildSettings(s))
}

// ── the report's text ───────────────────────────────────────────────────────
// A long text is written as {repeat, times} and a long answer as its
// UTF-16 length and SHA-256, so the file stays small; the replay does both.
type Long = string | { repeat: string; times: number }
const grow = (v: Long): string => (typeof v === 'string' ? v : v.repeat.repeat(v.times))
const fit = (s: string): unknown =>
  s.length <= 200 ? s : { length: s.length, sha256: createHash('sha256').update(s).digest('hex') }
const reportCases: [string, { title: Long; summary: Long; logTail: Long }][] = [
  ['plain', { title: 'Built', summary: 'ok', logTail: 'line' }],
  ['ansi', { title: '\u001b[31mred\u001b[0m', summary: '\u001b[1mbold', logTail: '\u001b[2K\u001b[1Gx' }],
  ['long summary', { title: 't', summary: { repeat: 's', times: 70_000 }, logTail: { repeat: 'l\n', times: 40_000 } }],
  ['long multi-byte', { title: 't', summary: { repeat: '\u00e9', times: 40_000 }, logTail: { repeat: '\u{1F600}', times: 20_000 } }],
]
for (const [name, input] of reportCases) {
  await rec('report.check_run_output', name, input, () => {
    const o = checkRunOutput({ title: grow(input.title), summary: grow(input.summary), logTail: grow(input.logTail) })
    return { title: fit(o.title), summary: fit(o.summary), text: fit(o.text) }
  })
}
for (const v of [0, 1, 1023, 1024, 1536, 1048576, 123456789, 5e12, 0.5]) {
  await rec('report.bytes', String(v), v, () => bytes(v))
}
for (const v of [0, 5, 999, 1000, 1500, 59_999, 60_000, 61_500, 3_600_000, 0.25]) {
  await rec('report.ms', String(v), v, () => ms(v))
}

// ── the webhook, whole ──────────────────────────────────────────────────────
const dir = mkdtempSync('/tmp/gh-')
writeFileSync(dir + '/webhook-secret', SECRET)
const DELIVERY = (n: number) => `0b7e5c3a-1d2f-4e6a-9b8c-${String(n).padStart(12, '0')}`
type Scenario = {
  fake: Omit<Fake, 'minted' | 'woke' | 'refreshed'>
  requests: { method?: string; event?: string; delivery?: string; body?: unknown; raw?: string; signature?: string }[]
}
const world = (o: Partial<Scenario['fake']> = {}): Scenario['fake'] => ({
  identity: { ownerId: 77, owner: 'acme' },
  installationId: 9001,
  apps: [{ name: 'widget', app: { ...app(), name: 'widget' } }],
  link: {},
  builds: [],
  deliveries: {},
  ...o,
})
const scenarios: [string, Scenario][] = [
  ['ping', { fake: world(), requests: [{ event: 'ping', body: { zen: 'z' } }] }],
  ['GET', { fake: world(), requests: [{ method: 'GET', event: 'ping', body: {} }] }],
  ['bad signature', { fake: world(), requests: [{ event: 'ping', body: {}, signature: 'sha256=' + '0'.repeat(64) }] }],
  ['not json', { fake: world(), requests: [{ event: 'ping', raw: 'nope' }] }],
  ['array body', { fake: world(), requests: [{ event: 'ping', raw: '[]' }] }],
  ['bad delivery id', { fake: world(), requests: [{ event: 'ping', delivery: 'abc', body: {} }] }],
  ['bad event', { fake: world(), requests: [{ event: 'Push', body: {} }] }],
  ['push queues', { fake: world(), requests: [{ event: 'push', body: push() }] }],
  ['push replayed under the same id', { fake: world(), requests: [{ event: 'push', body: push() }, { event: 'push', body: push() }] }],
  ['push replayed under a new id', { fake: world(), requests: [{ event: 'push', body: push() }, { event: 'push', delivery: DELIVERY(2), body: push() }] }],
  ['newer push supersedes', { fake: world(), requests: [{ event: 'push', body: push() }, { event: 'push', delivery: DELIVERY(2), body: push({ after: SHA('3') }) }] }],
  ['delayed older push after newer', { fake: world(), requests: [{ event: 'push', delivery: DELIVERY(2), body: push({ after: SHA('3') }) }, { event: 'push', body: push() }] }],
  // The same, as a real branch moves it: 1 → 2, then 2 → 3, the second delivered first.
  ['delayed older push in a chain', { fake: world(), requests: [{ event: 'push', delivery: DELIVERY(2), body: push({ before: SHA('2'), after: SHA('3') }) }, { event: 'push', body: push() }] }],
  ['push already running', { fake: world({ builds: [{ ...row({ id: bid(9), sha: SHA('2'), state: 'building' }) }] }), requests: [{ event: 'push', body: push() }] }],
  ['push already built', { fake: world({ builds: [{ ...row({ id: bid(9), sha: SHA('2'), state: 'succeeded' }) }] }), requests: [{ event: 'push', body: push() }] }],
  ['push no identity', { fake: world({ identity: null }), requests: [{ event: 'push', body: push() }] }],
  ['push bad payload', { fake: world(), requests: [{ event: 'push', body: { ref: 'refs/heads/main' } }] }],
  ['push to an unlinked app links it', { fake: world({ apps: [{ name: 'widget', app: { ...app({ githubRepoId: null }), name: 'widget' } }], link: { widget: 4242 } }), requests: [{ event: 'push', body: push() }] }],
  ['push to an unlinked app, link pins another', { fake: world({ apps: [{ name: 'widget', app: { ...app({ githubRepoId: null }), name: 'widget' } }], link: { widget: 5 } }), requests: [{ event: 'push', body: push() }] }],
  ['push for no app', { fake: world({ apps: [] }), requests: [{ event: 'push', body: push() }] }],
  ['installation event', { fake: world(), requests: [{ event: 'installation', body: { action: 'created' } }] }],
  ['repository renamed', { fake: world(), requests: [{ event: 'repository', body: { action: 'renamed', repository: { id: 4242 } } }] }],
  ['other event', { fake: world(), requests: [{ event: 'issues', body: { action: 'opened' } }] }],
  ['action not a word', { fake: world(), requests: [{ event: 'issues', body: { action: 'Opened!' } }] }],
]
for (const [name, sc] of scenarios) {
  g.__fake = { ...structuredClone(sc.fake), minted: 0, woke: 0, refreshed: 0 }
  const answers = []
  logged.length = 0
  for (const r of sc.requests) {
    const raw = r.raw ?? JSON.stringify(r.body)
    const signature =
      r.signature ?? 'sha256=' + createHmac('sha256', SECRET).update(raw).digest('hex')
    const res = await handleGithubWebhook(
      new Request('http://hooks.local/api/github/webhook', {
        method: r.method ?? 'POST',
        headers: {
          'x-github-delivery': r.delivery ?? DELIVERY(1),
          'x-github-event': r.event ?? 'ping',
          'x-hub-signature-256': signature,
        },
        body: (r.method ?? 'POST') === 'GET' ? undefined : raw,
      }),
      { env: (k: string) => (k === 'GITHUB_APP_DIR' ? dir : undefined), now: () => T0 } as never,
    )
    answers.push({ status: res.status, body: await res.json() })
  }
  const f = g.__fake
  out.push({
    op: 'webhook',
    case: name,
    input: { fake: sc.fake, requests: sc.requests },
    output: {
      answers,
      deliveries: f.deliveries,
      builds: f.builds.map((b) => ({ id: b.id, sha: b.sha, state: b.state, phase: b.phase })),
      outcomes: logged.map((l) => l.replace(/^.* outcome /, "")),
      woke: f.woke,
      refreshed: f.refreshed,
    },
  })
}

// One exchange per line: small, and a re-record diffs by case.
process.stdout.write("[\n" + out.map((x) => JSON.stringify(x)).join(",\n") + "\n]\n")
