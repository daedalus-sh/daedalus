// Records lib/build-stats.ts `buildStats` (and through it
// lib/build-display.ts `buildTimeline`) on synthetic rows, into
// builder.json: [{op, case, input: {args}, output: {value}}]. Rows are
// written in the ledger's shape (times in ms) and handed to Node as
// buildsSince returns them (ISO strings). Pure: nothing is faked. The Rust
// replay is deploy/tests/builder.rs.
const s = await import('/w/app/src/lib/build-stats.ts')

const T = 1_780_000_000_000
const row = (over: Record<string, unknown> = {}) => ({
  id: 'b-1', appId: 'id-iris', app: 'iris', lane: 'main', prNumber: null,
  sha: '0123456789abcdef0123456789abcdef01234567', strategy: 'auto', resolvedStrategy: null,
  publish: 'live', requestedBy: 'webhook', actor: null, deliveryId: null, state: 'succeeded', phase: '',
  error: null, detected: null, warnings: null, facts: null, checks: null, digest: null, imageRef: null,
  sizeBytes: null, timings: {}, checkRunId: null, deploymentId: null, reported: false,
  createdAt: T, startedAt: T + 1000, updatedAt: T + 61_000, ...over,
})
const iso = (ms: number) => new Date(ms).toISOString()
const asNode = (r: ReturnType<typeof row>) => ({
  id: r.id, app: r.app, sha: r.sha, state: r.state, publish: r.publish, phase: r.phase, error: r.error,
  timings: r.timings, createdAt: iso(r.createdAt as number),
  startedAt: r.startedAt === null ? null : iso(r.startedAt as number), updatedAt: iso(r.updatedAt as number),
})

const sets: [string, ReturnType<typeof row>[], number?][] = [
  ['empty', []],
  ['one success', [row({ timings: { clone: 1200, detect: 300, build: 40_000, push: 5000 } })]],
  ['mixed', [
    row({ id: 'b-9', app: 'hermes', createdAt: T + 9000, timings: { cloning: 1000, building: 30_000, publishing: 2000, extra: 7 } }),
    row({ id: 'b-8', app: 'iris', state: 'failed', phase: '', error: '\n  boom: exit 1  \nmore', createdAt: T + 8000, updatedAt: T + 20_000, timings: { clone: 900, detect: 200 } }),
    row({ id: 'b-7', app: 'iris', state: 'failed', phase: 'building', error: 'oom', createdAt: T + 7000, timings: { clone: 800, detect: 250, building: 5000 } }),
    row({ id: 'b-6', app: 'a-b', state: 'failed', phase: 'odd', error: null, createdAt: T + 6000, startedAt: null, timings: { clone: 1, detect: 2, checks: 3, build: 4, push: 5 } }),
    row({ id: 'b-5', app: 'iris', state: 'succeeded', createdAt: T + 5000, startedAt: T + 5000, updatedAt: T + 50_000, timings: { clone: 700, prepare: 100, check: 9000, build: 20_000, publish: 1000 } }),
    row({ id: 'b-4', app: 'hermes', state: 'cancelled', createdAt: T + 4000, startedAt: null }),
    row({ id: 'b-3', app: 'ab', state: 'building', phase: 'building', createdAt: T + 3000, timings: { clone: 10 } }),
    row({ id: 'b-2', app: 'iris', state: 'succeeded', createdAt: T + 2000, startedAt: T + 3000, updatedAt: T + 2500 }),
    row({ id: 'b-1', app: 'hermes', state: 'failed', phase: '', error: '', createdAt: T + 8000, updatedAt: T + 9000, timings: {} }),
  ]],
  ['failure limit', Array.from({ length: 5 }, (_, i) => row({ id: `f-${i}`, state: 'failed', error: `e${i}`, createdAt: T - i * 10 })), 3],
]
const out: unknown[] = []
for (const [c, rows, limit] of sets)
  out.push({ op: 'stats', case: c, input: { args: { rows, limit: limit ?? 8 } }, output: { value: s.buildStats(rows.map(asNode) as never, limit ?? 8) } })
for (const x of out) process.stdout.write(JSON.stringify(x) + '\n')
