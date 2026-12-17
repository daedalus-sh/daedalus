// Records lib/build-display.ts's two shapers of the builds pages,
// `summarizeBuild` and `deployOutcome`, on synthetic rows, into views.json:
// [{op, case, input: {args}, output: {value}}]. Pure functions: nothing is
// faked. The Rust replay is deploy/tests/views.rs.
const d = await import('/w/app/src/lib/build-display.ts')

const row = (over: Record<string, unknown> = {}) => ({
  id: 'b-1', appId: 'id-iris', app: 'iris', lane: 'main', prNumber: null,
  sha: '0123456789abcdef0123456789abcdef01234567', strategy: 'auto', resolvedStrategy: null,
  publish: 'live', requestedBy: 'webhook', actor: null, deliveryId: 'd-1', state: 'queued', phase: '',
  error: null, detected: null, warnings: null, facts: null, checks: null, digest: null, imageRef: null,
  sizeBytes: null, timings: {}, checkRunId: null, deploymentId: null, reported: false,
  createdAt: 1_780_000_000_000, startedAt: null, updatedAt: 1_780_000_000_500, ...over,
})
const asNode = (r: ReturnType<typeof row>) => ({
  ...r,
  createdAt: new Date(r.createdAt as number),
  startedAt: r.startedAt === null ? null : new Date(r.startedAt as number),
  updatedAt: new Date(r.updatedAt as number),
})
const out: unknown[] = []
const rows: [string, ReturnType<typeof row>][] = [
  ['queued', row()],
  ['running, operator', row({ state: 'building', phase: 'railpack', requestedBy: 'operator', actor: 'alice', resolvedStrategy: 'railpack', startedAt: 1_780_000_000_250 })],
  ['failed', row({ state: 'failed', error: 'exit 1', strategy: 'dockerfile', publish: 'candidate', startedAt: 1_780_000_000_001 })],
]
for (const [c, r] of rows) out.push({ op: 'summary', case: c, input: { args: r }, output: { value: d.summarizeBuild(asNode(r) as never) } })

const dep = { result: 'deployed', startedAt: '2026-12-02T00:00:00.000Z', httpCode: '200' }
const outcomes: [string, Record<string, unknown>][] = [
  ['not succeeded', { state: 'failed', publish: 'live', digest: null, deployEnable: true, imageOverride: null, deployment: null }],
  ['candidate', { state: 'succeeded', publish: 'candidate', digest: 'sha256:a', deployEnable: true, imageOverride: null, deployment: dep }],
  ['deployed', { state: 'succeeded', publish: 'live', digest: 'sha256:a', deployEnable: false, imageOverride: 'x', deployment: dep }],
  ['deployed, no code', { state: 'succeeded', publish: 'live', digest: 'sha256:a', deployEnable: true, imageOverride: null, deployment: { ...dep, httpCode: null } }],
  ['frozen', { state: 'succeeded', publish: 'live', digest: 'sha256:a', deployEnable: false, imageOverride: 'x', deployment: null }],
  ['image override', { state: 'succeeded', publish: 'live', digest: 'sha256:a', deployEnable: true, imageOverride: 'r/x:1', deployment: null }],
  ['empty override', { state: 'succeeded', publish: 'live', digest: 'sha256:a', deployEnable: true, imageOverride: '', deployment: null }],
  ['waiting', { state: 'succeeded', publish: 'live', digest: 'sha256:a', deployEnable: true, imageOverride: null, deployment: null }],
]
for (const [c, a] of outcomes) out.push({ op: 'outcome', case: c, input: { args: a }, output: { value: d.deployOutcome(a as never) } })
for (const x of out) process.stdout.write(JSON.stringify(x) + '\n')
