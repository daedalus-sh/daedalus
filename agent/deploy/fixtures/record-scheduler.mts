// Records one turn of Node's real scheduler (core/builds/scheduler.ts runTick,
// with dispatch.ts under it) for each state of the queue, into
// scheduler.json: [{op: "scheduler.tick", case, input: {world}, output}].
// The Rust replay (deploy/tests/scheduler.rs) runs the same world through
// `run_tick` against the real ledger and compares.
//
// Effects are off: every edge a tick touches is faked by module below, and
// what it asked of each is recorded as a call. The repository fake keeps
// the rows in memory and ports the one guard that decides whether a write
// lands (repo/builds.ts updateFromStatus and claimQueued's WHERE clauses),
// so the rows after the turn are what Postgres would hold. The detection's
// warnings are not judged here (detect.json covers them): the fake answers a
// marker naming the app, as the Rust host in the replay does.
import { registerHooks } from 'node:module'

type Row = Record<string, unknown> & { id: string; state: string; app: string }
type World = {
  now: number
  rows: Row[]
  status: { available: boolean; data: unknown; stale: boolean; error: string | null }
  follow: { outcome: string | null; detail: string } | 'not_found' | 'unanswered'
  start: { started: true; run: string } | { started: false; detail: string }
  installation: 'ok' | 'not-installed' | 'unavailable'
  apps: Record<string, unknown>[]
  committed: Record<string, unknown>
  registerRunning: boolean
  calls: unknown[]
  minted: number
}
type Consts = { terminal: readonly string[]; active: readonly string[]; verdicts: readonly string[] }
const g = globalThis as unknown as { __w: World; __c: Consts }

const mock = (code: string) => ({
  shortCircuit: true,
  url:
    'data:text/javascript,' +
    encodeURIComponent(`const w = () => globalThis.__w;\nconst c = () => globalThis.__c;\n${code}`),
})
const MOCKS: Record<string, string> = {
  '/lib/repo/builds.ts': `
    const dated = (r) => { for (const k of ['createdAt', 'startedAt', 'updatedAt']) if (typeof r[k] === 'number') r[k] = new Date(r[k]); return r }
    const copy = (r) => r && dated(structuredClone(r))
    const byCreated = (a, b) => a.createdAt - b.createdAt
    const ms = (v) => (v instanceof Date ? v.getTime() : v)
    export function toBuildRow(r) { return { ...r } }
    export async function activeBuilds() {
      return w().rows.filter((r) => c().active.includes(r.state)).sort(byCreated).map(copy)
    }
    export async function queuedBuilds() {
      return w().rows.filter((r) => r.state === 'queued').sort(byCreated).map(copy)
    }
    export async function getBuild(id) { return copy(w().rows.find((r) => r.id === id)) }
    export async function latestSucceeded(appId, lane = 'main', publish) {
      return copy(w().rows
        .filter((r) => r.appId === appId && r.lane === lane && r.state === 'succeeded' && (publish === undefined || r.publish === publish))
        .sort((a, b) => b.createdAt - a.createdAt)[0])
    }
    export async function buildsOfSha(appId, lane, publish, sha, limit = 10) {
      return w().rows
        .filter((r) => r.appId === appId && r.lane === lane && r.publish === publish && r.sha === sha)
        .sort((a, b) => b.createdAt - a.createdAt).slice(0, limit).map(copy)
    }
    const FIELDS = ['state', 'phase', 'error', 'resolvedStrategy', 'detected', 'warnings', 'checks',
      'timings', 'facts', 'digest', 'imageRef', 'sizeBytes', 'startedAt', 'updatedAt']
    export async function updateFromStatus(id, patch, source) {
      const clean = {}
      for (const k of FIELDS) if (k in patch) clean[k] = ms(patch[k])
      w().calls.push({ update: { id, source, fields: Object.keys(clean) } })
      const r = w().rows.find((x) => x.id === id)
      if (r === undefined) return undefined
      const open = !c().terminal.includes(r.state)
      const hostFinal = source === 'host' && clean.state !== undefined && c().terminal.includes(clean.state)
        ? clean.state : null
      let ok = open
      let reported = r.reported
      if (hostFinal !== null) {
        const else_ = clean.error === undefined
          ? r.state !== hostFinal
          : r.state !== hostFinal || r.error !== clean.error
        const verdict = r.state === 'failed' && c().verdicts.includes(r.error) && else_
        ok = open || verdict
        if (r.state === 'failed') reported = false
      }
      if (!ok) return undefined
      Object.assign(r, { updatedAt: Date.now() }, clean, { reported })
      const out = copy(r)
      for (const k of ['detected', 'warnings', 'facts', 'checks', 'timings']) delete out[k]
      return out
    }
    export async function claimQueued(id, now) {
      w().calls.push({ claim: id })
      const r = w().rows.find((x) => x.id === id)
      if (r === undefined || r.state !== 'queued') return undefined
      Object.assign(r, { state: 'cloning', phase: 'requested', startedAt: ms(now), updatedAt: ms(now) })
      const out = copy(r)
      for (const k of ['detected', 'warnings', 'facts', 'checks', 'timings']) delete out[k]
      return out
    }
    export async function insertOrSupersedeQueued(input) {
      w().calls.push({ insert: { appId: input.appId, lane: input.lane, sha: input.sha, publish: input.publish, requestedBy: input.requestedBy } })
      const inLane = (r) => r.appId === input.appId && r.lane === input.lane && r.state === 'queued'
      const waiting = w().rows.find(inLane)
      if (waiting && waiting.sha === input.sha) return { row: waiting, superseded: [], alreadyQueued: true }
      const superseded = w().rows.filter(inLane)
      for (const r of superseded) { r.state = 'superseded'; r.phase = 'superseded by ' + input.sha.slice(0, 7) }
      const row = { id: input.id, appId: input.appId, app: w().rows.find((r) => r.appId === input.appId)?.app ?? '',
        lane: input.lane, prNumber: input.prNumber ?? null, sha: input.sha, strategy: input.strategy, resolvedStrategy: null,
        publish: input.publish, requestedBy: input.requestedBy, actor: input.actor ?? null, deliveryId: input.deliveryId ?? null,
        state: 'queued', phase: '', error: null, detected: null, warnings: null, facts: null, checks: null, digest: null,
        imageRef: null, sizeBytes: null, timings: {}, checkRunId: null, deploymentId: null, reported: false,
        createdAt: Date.now(), startedAt: null, updatedAt: Date.now() }
      w().rows.push(row)
      return { row, superseded, alreadyQueued: false }
    }`,
  '/host/build-verb.ts': `
    export async function readBuildStatus() { return { ...w().status, generatedAt: null, ageMs: null } }
    export async function startBuild(_ctx, req) {
      w().calls.push({ start: req })
      return w().start
    }`,
  '/core/github-app.ts': `
    export async function installationState() {
      const s = w().installation
      return s === 'unavailable' ? { available: false } : { available: true, data: { state: s } }
    }`,
  '/lib/repo/apps.ts': `
    export async function listApps() { return structuredClone(w().apps) }
    export async function getApp(name) { return structuredClone(w().apps.find((a) => a.name === name)) }`,
  '/host/site-registry.ts': `
    export async function readCommittedRegistry() { return { apps: structuredClone(w().committed) } }
    export function isAwaitingEntry(e) { return e !== null && typeof e === 'object' && e.awaitingImage === true }`,
  '/host/register.ts': `
    export async function readRegisterStatus() { return { state: w().registerRunning ? 'running' : 'idle' } }`,
  '/core/builds/report.ts': `
    export async function reportBuildChange(_ctx, row) {
      w().calls.push({ report: { id: row.id, state: row.state, phase: row.phase, error: row.error } })
    }
    export async function reportTick() { w().calls.push({ reportTick: true }) }`,
  '/lib/apps/setup.ts': `
    export async function settleNewApps() { w().calls.push({ settleNewApps: true }) }`,
  '/host/app-icon.ts': `
    export function forgetAppIcon(app) { w().calls.push({ forgetIcon: app }) }`,
  '/lib/build-detect.ts': `
    export function appFacts() { return {} }
    export function statusWarnings(status) { return [{ marker: status.app }] }`,
  '/core/builds/sweep.ts': `
    export async function runSweep() { throw new Error('the sweep is not part of a tick') }`,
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
// Ids the engine mints (a branch tip's build), in order, as the Rust replay mints them.
crypto.randomUUID = () => `c0000000-0000-4000-8000-${String(++g.__w.minted).padStart(12, '0')}` as never
Date.now = () => (g.__w ? g.__w.now : realNow())

const A = '/w/app/src/'
const builds = await import(A + 'lib/builds.ts')
const queue = await import(A + 'lib/build-queue.ts')
g.__c = {
  terminal: builds.TERMINAL_BUILD_STATES,
  active: builds.ACTIVE_BUILD_STATES,
  verdicts: queue.ENGINE_VERDICTS,
}
const { runTick, freshState } = await import(A + 'core/builds/scheduler.ts')
const { serializeBuildRequest } = builds

// ── the world ───────────────────────────────────────────────────────────────
const SHA = (c: string) => c.repeat(40)
const T0 = 1_780_000_000_000
const bid = (n: number) => `b0000000-0000-4000-8000-${String(n).padStart(12, '0')}`
const row = (o: Record<string, unknown>): Row =>
  ({
    id: bid(1),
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
  }) as Row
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
const app = (o: Record<string, unknown> = {}) => ({
  id: 'a1',
  name: 'widget',
  buildOnBox: true,
  githubRepoId: 4242,
  buildStrategy: 'auto',
  buildPublish: 'live',
  railpackEnv: {},
  ...o,
})
const NONE = { available: false, data: null, stale: false, error: null }
const has = (s: unknown, stale = false) => ({ available: true, data: s, stale, error: null })
const DISPATCHED = { id: bid(1), run: 'daedalus-build@r1', at: T0 + 1_000 }

type Case = Partial<Omit<World, 'calls' | 'minted'>> & {
  state?: { dispatched?: unknown; seenStatus?: string | null; detectedSeen?: unknown }
}
const world = (c: Case): World => ({
  now: T0 + 2_000,
  rows: [],
  status: NONE,
  follow: { outcome: null, detail: '' },
  start: { started: true, run: 'daedalus-build@r1' },
  installation: 'ok',
  apps: [app()],
  committed: { widget: {} },
  registerRunning: false,
  calls: [],
  minted: 0,
  ...c,
})

const cases: [string, Case][] = [
  // the queue is empty
  ['empty', {}],
  ['empty, the host still reports a finished build', { status: has(status({ state: 'succeeded' })) }],
  // one queued, nothing in flight
  ['queued: dispatched', { rows: [row({})] }],
  ['queued: the start is refused', { rows: [row({})], start: { started: false, detail: 'egress fence missing' } }],
  ['queued: app not in apps.json yet is held', { rows: [row({})], committed: {} }],
  ['queued: a local-source entry is held', { rows: [row({})], committed: { widget: { sourceMode: 'local' } } }],
  ['queued: an awaiting entry waits while a register writes', { rows: [row({})], committed: { widget: { awaitingImage: true } }, registerRunning: true }],
  ['queued: unpinned repository is held', { rows: [row({})], apps: [app({ githubRepoId: null })] }],
  ['queued: box builds off is cancelled', { rows: [row({})], apps: [app({ buildOnBox: false })] }],
  ['queued: the app is gone', { rows: [row({})], apps: [] }],
  ['queued: the App is not installed', { rows: [row({})], installation: 'not-installed' }],
  ['queued: an unreadable installation is not uninstalled', { rows: [row({})], installation: 'unavailable' }],
  ['queued: the env the contract refuses', { rows: [row({})], apps: [app({ railpackEnv: { PATH: '/x' } })] }],
  ['queued: main before a pull request', { rows: [row({ id: bid(2), lane: 'pr', prNumber: 3, createdAt: T0 - 9 }), row({})] }],
  // a build started and not yet in the status file
  ['dispatched: still running', { rows: [row({ state: 'cloning', phase: 'requested', startedAt: T0 + 1_000 })], state: { dispatched: DISPATCHED } }],
  ['dispatched: its unit ended first', { rows: [row({ state: 'cloning', phase: 'requested', startedAt: T0 + 1_000 })], follow: { outcome: 'failed', detail: 'the build was refused' }, state: { dispatched: DISPATCHED } }],
  ['dispatched: its unit ended without words', { rows: [row({ state: 'cloning', phase: 'requested', startedAt: T0 + 1_000 })], follow: { outcome: 'failed', detail: '' }, state: { dispatched: DISPATCHED } }],
  ['dispatched: the controller forgot the run', { rows: [row({ state: 'cloning', phase: 'requested', startedAt: T0 + 1_000 })], follow: 'not_found', state: { dispatched: DISPATCHED } }],
  ['dispatched: the controller does not answer', { rows: [row({ state: 'cloning', phase: 'requested', startedAt: T0 + 1_000 })], follow: 'unanswered', state: { dispatched: DISPATCHED } }],
  ['dispatched: the status names it', { rows: [row({ state: 'cloning', phase: 'requested', startedAt: T0 + 1_000 })], status: has(status({ state: 'cloning', phase: 'cloning', updatedAt: new Date(T0 + 1_500).toISOString() })), state: { dispatched: DISPATCHED } }],
  ['dispatched: queued behind it waits', { rows: [row({ state: 'cloning', phase: 'requested', startedAt: T0 + 1_000 }), row({ id: bid(2), sha: SHA('b'), createdAt: T0 + 1 })], state: { dispatched: DISPATCHED } }],
  // a running build and the host's word
  ['running: a phase moves on', { now: T0 + 61_000, rows: [row({ state: 'cloning', phase: 'requested', startedAt: T0 })], status: has(status()) }],
  ['running: a heartbeat alone', { now: T0 + 61_000, rows: [row({ state: 'building', phase: 'building image', startedAt: T0, updatedAt: T0 + 30_000 })], status: has(status()) }],
  ['running: an unchanged status already folded', { now: T0 + 61_000, rows: [row({ state: 'building', phase: 'building image', startedAt: T0, updatedAt: T0 + 60_000 })], status: has(status()), state: { seenStatus: 'CURRENT' } }],
  ['running: detection arrives', { now: T0 + 61_000, rows: [row({ state: 'detecting', phase: 'detecting', startedAt: T0 })], status: has(status({ state: 'checking', phase: 'checking', detected: { framework: 'vite' }, repo: { lockfile: 'pnpm' } })) }],
  ['running: the same detection again', { now: T0 + 61_000, rows: [row({ state: 'checking', phase: 'checking', startedAt: T0 })], status: has(status({ state: 'checking', phase: 'checks', detected: { framework: 'vite' }, repo: { lockfile: 'pnpm' } })), state: { detectedSeen: { id: bid(1), hash: 'SAME' } } }],
  ['running: succeeded live', { now: T0 + 70_000, rows: [row({ state: 'publishing', phase: 'publishing', startedAt: T0 })], status: has(status({ state: 'succeeded', phase: 'done', digest: 'sha256:' + 'f'.repeat(64), imageRef: 'registry.example/widget@sha256:' + 'f'.repeat(64), sizeBytes: 123456789, timings: { build: 61000 }, checks: { ran: ['typecheck'], failed: null } })) }],
  ['running: succeeded as a candidate', { now: T0 + 70_000, rows: [row({ state: 'publishing', phase: 'publishing', publish: 'candidate', startedAt: T0 })], status: has(status({ state: 'succeeded', phase: 'done', digest: 'sha256:' + 'e'.repeat(64) })) }],
  ['running: failed, and the next queued starts', { now: T0 + 70_000, rows: [row({ state: 'building', phase: 'building image', startedAt: T0 }), row({ id: bid(2), sha: SHA('b'), createdAt: T0 + 1 })], status: has(status({ state: 'failed', phase: 'failed', error: 'build failed\nsecond line' })) }],
  ['running: the status went stale', { now: T0 + 70_000 + 5 * 60_000, rows: [row({ state: 'building', phase: 'building image', startedAt: T0 })], status: has(status(), true) }],
  ['running: nobody speaks for it past the cap', { now: T0 + 101 * 60_000, rows: [row({ state: 'building', phase: 'building image', startedAt: T0 })] }],
  ['running: the host runs another build', { now: T0 + 61_000, rows: [row({ state: 'building', phase: 'building image', startedAt: T0 })], status: has(status({ id: bid(7) })) }],
  ['running: superseded with a tip', { now: T0 + 70_000, rows: [row({ state: 'cloning', phase: 'cloning', startedAt: T0 })], status: has(status({ state: 'superseded', phase: 'superseded', tip: SHA('e') })) }],
  ['running: superseded with a tip that last failed', { now: T0 + 70_000, rows: [row({ state: 'cloning', phase: 'cloning', startedAt: T0 }), row({ id: bid(3), sha: SHA('e'), state: 'failed', error: 'build failed', createdAt: T0 - 50 })], status: has(status({ state: 'superseded', phase: 'superseded', tip: SHA('e') })) }],
  // a finished row and the host's word
  ['finished: the host overturns interrupted', { now: T0 + 70_000, rows: [row({ state: 'failed', phase: 'failed', error: 'interrupted', startedAt: T0, reported: true })], status: has(status({ state: 'succeeded', phase: 'done' })) }],
  ['finished: the host agrees with a real failure', { now: T0 + 70_000, rows: [row({ state: 'failed', phase: 'failed', error: 'build failed', startedAt: T0, reported: true })], status: has(status({ state: 'failed', phase: 'failed', error: 'other words' })) }],
  ['finished: an unreadable status', { status: { available: false, data: null, stale: false, error: 'version: expected 1' } }],
]

function plain(v: unknown): unknown {
  if (v instanceof Date) return v.getTime()
  if (Array.isArray(v)) return v.map(plain)
  if (v !== null && typeof v === 'object') {
    return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, plain(x)]))
  }
  return v
}

const out: unknown[] = []
for (const [name, c] of cases) {
  const w = world(c)
  const input = structuredClone({ ...w, calls: undefined, minted: undefined })
  // The status file holds JSON: the TypeScript decodes it as readSnapshot does.
  if (w.status.available) {
    w.status = { ...w.status, data: builds.buildStatusDecoder(w.status.data, '') }
  }
  g.__w = w
  const state = freshState(T0)
  Object.assign(state, c.state ?? {})
  if (c.state?.detectedSeen !== undefined && w.status.available) {
    // 'SAME' stands for the hash of this case's own detection.
    const { createHash } = await import('node:crypto')
    const s = w.status.data as { detected: unknown; repo: unknown }
    state.detectedSeen = {
      id: bid(1),
      hash: createHash('sha256').update(JSON.stringify([s.detected, s.repo])).digest('base64'),
    }
  }
  if (c.state?.seenStatus === 'CURRENT' && w.status.available) {
    // 'CURRENT' stands for the key of this case's own status, as the tick writes it.
    const s = w.status.data as { id: string; state: string; phase: string; updatedAt: string }
    state.seenStatus = `${s.id} ${s.state} ${s.phase} ${s.updatedAt}`
  }
  const ctx = {
    controller: {
      call: async (method: string, args: { run: string }) => {
        if (method !== 'root.follow') throw new Error(`unexpected ${method}`)
        w.calls.push({ follow: args.run })
        if (w.follow === 'not_found') throw Object.assign(new Error('gone'), { code: 'not_found' })
        if (w.follow === 'unanswered') throw new Error('timeout')
        return { run: w.follow }
      },
    },
  }
  logged.length = 0
  let result: unknown
  try {
    const inFlight = await runTick(ctx as never, new Date(w.now), state)
    result = {
      ok: {
        inFlight,
        rows: plain(w.rows),
        calls: w.calls.map((x) => {
          const s = (x as { start?: unknown }).start
          return s === undefined ? x : { start: serializeBuildRequest(s as never) }
        }),
        state: {
          dispatched: state.dispatched,
          seenStatus: state.seenStatus,
          detectedSeen: state.detectedSeen === null ? null : state.detectedSeen.id,
        },
        log: [...logged],
      },
    }
  } catch (e) {
    result = { error: (e as Error).message }
  }
  out.push({ op: 'scheduler.tick', case: name, input, output: result })
}
process.stdout.write('[\n' + out.map((x) => JSON.stringify(x)).join(',\n') + '\n]\n')
