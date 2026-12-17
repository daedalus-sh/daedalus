// Records lib/apps/tabs.ts `loadAppTab` (with lib/apps/deployments.ts's real
// journal ingest) on one synthetic world, into app-tab.json:
// [{op, case, input: {world, args}, output: {value, calls}}]. Run by
// record.sh; the Rust replay (deploy/tests/app_tab.rs) runs the same world
// through its host fake.
//
// Faked by module: the registry row, every other area's read (metrics,
// access, secrets, env snapshot, tasks, VPN, the deploy record), the
// registry's image labels, the deployments table (in memory) and the build
// reads (computed here with the real summarizeBuild and detectionFromStatus
// over the world's rows). The journal is a real file under a scratch
// DEPLOY_STATE_DIR. `new Date()` reads a fake clock.
import { registerHooks } from 'node:module'
import { mkdtempSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'

const g = globalThis as unknown as Record<string, any>
const w = () => g.__w
const mock = (code: string) => ({
  shortCircuit: true,
  url: 'data:text/javascript,' + encodeURIComponent(`const w = () => globalThis.__w;\n${code}`),
})
const MOCKS: Record<string, string> = {
  '/lib/repo/apps.ts': `export async function getApp(name) {
      const a = w().apps.find((x) => x.name === name)
      return a && { ...a, updatedAt: new Date(a.updatedAt) } }`,
  '/lib/repo/build-views.ts': `
    export async function overviewBuild(appId) { return structuredClone(w().overview[appId] ?? null) }
    export async function recentBuilds(appId, limit) { w().calls.push({ recentBuilds: [appId, limit] }); return structuredClone(w().recent[appId] ?? []) }`,
  '/lib/repo/deployments.ts': `
    export const sha256Digest = (d) => (d.startsWith('sha256:') ? d : 'sha256:' + d)
    export const deploymentKey = (digest, startedAt) => sha256Digest(digest) + '@' + startedAt.toISOString()
    export async function deploymentKeysSince(appId, since) {
      return new Set(w().table.filter((r) => r.appId === appId && r.startedAt >= since.getTime()).map((r) => deploymentKey(r.digest, new Date(r.startedAt))))
    }
    export async function insertDeployments(rows) {
      for (const r of rows) {
        w().table.push({ ...r, id: 'dep-' + (++w().minted), digest: sha256Digest(r.digest),
          previousDigest: r.previousDigest ? sha256Digest(r.previousDigest) : null,
          startedAt: r.startedAt.getTime(), finishedAt: r.finishedAt.getTime(),
          imageCreatedAt: r.imageCreatedAt ? r.imageCreatedAt.getTime() : null })
      }
    }
    export async function listDeployments(appId, limit = 25) {
      return w().table.filter((r) => r.appId === appId)
        .sort((a, b) => b.startedAt - a.startedAt || (a.id < b.id ? 1 : a.id > b.id ? -1 : 0))
        .slice(0, limit)
        .map((r) => ({ ...r, startedAt: new Date(r.startedAt), finishedAt: new Date(r.finishedAt),
          imageCreatedAt: r.imageCreatedAt === null ? null : new Date(r.imageCreatedAt) }))
    }`,
  '/host/registry.ts': `
    export async function imageInfo(repo, ref) {
      w().calls.push({ imageInfo: [repo, ref] })
      const i = w().images[ref] ?? {}
      return { revision: i.revision ?? null, sourceUrl: i.sourceUrl ?? null, createdAt: i.createdAt ? new Date(i.createdAt) : null }
    }
    export function commitUrl(sourceUrl, revision) {
      if (!sourceUrl || !revision) return null
      return sourceUrl.replace(/\\.git$/, '').replace(/\\/$/, '') + '/commit/' + revision
    }`,
  '/host/deploy.ts': `export async function lastDeploy(app) { const d = w().lastDeploy[app]; return d ? { digest: d } : null }`,
  '/host/access.ts': `
    export async function appAccess(host, win) { w().calls.push({ access: host }); return { host, win } }
    export function noAccess(win) { return { none: win } }`,
  '/host/app-secrets.ts': `export async function readAppSecrets(name) { return [{ key: 'S_' + name }] }`,
  '/host/contract/domains/apps.ts': `export async function nixApps() { return { data: { operatorSecretApps: w().operatorSecretApps } } }`,
  '/host/env-snapshot.ts': `export async function readEnvSnapshot(name, declared, op) {
      w().calls.push({ env: [name, [...declared], op] })
      return structuredClone(w().env) }`,
  '/lib/apps/metrics.ts': `
    export const NO_RESOURCES = { none: 'resources' }
    export const NO_DATABASE = { none: 'database' }
    export const NO_VPN = { none: 'vpn' }
    export async function appResources(_c, name) { return { cpu: name } }
    export async function databaseSize(_c, name) { return 4096 }
    export async function logVolume(_c, name) { return 12 }
    export async function activityLog(_c, name, n) { w().calls.push({ activity: [name, n] }); return w().activity.map((a) => ({ ts: new Date(a.ts), line: a.line })) }
    export async function appDatabase(_c, name) { return { db: name } }
    export async function appVpn(_c, container) { return { vpn: container } }`,
  '/lib/apps/tasks.ts': `export async function loadTasksTab(name) { return { tasks: name } }`,
}
registerHooks({
  resolve(specifier, context, next) {
    const r = next(specifier, context)
    for (const [suffix, code] of Object.entries(MOCKS)) if (r.url.endsWith(suffix)) return mock(code)
    return r
  },
})
const NOW = Date.parse('2026-12-01T12:00:00.000Z')
Date.now = () => NOW
const RealDate = Date
globalThis.Date = class extends RealDate {
  constructor(...a: unknown[]) {
    super(...((a.length ? a : [NOW]) as []))
  }
} as DateConstructor

const display = await import('/w/app/src/lib/build-display.ts')
const detect = await import('/w/app/src/lib/build-detect.ts')
const tabs = await import('/w/app/src/lib/apps/tabs.ts')

const app = (over: Record<string, unknown>) => ({
  id: 'id-iris', name: 'iris', stage: 'live', awaitingImage: false, managedInNix: false,
  sourceMode: 'registry', deployEnable: true, image: null, hostname: null, postgres: true,
  objectStorage: false, litellm: false, prometheus: false, mail: false, authMode: 'none',
  authHealthPath: null, authIsolated: false, authAllowedGroups: null, authBypassRule: null,
  egressContainer: 'gluetun', egressHostPort: null, limitCpus: null, limitMemoryMb: null,
  limitPids: null, description: '', notes: {}, githubRepoId: 7, buildStrategy: 'auto',
  buildPublish: 'live', railpackEnv: {}, buildOnBox: true, updatedAt: '2026-12-01T10:00:00.000Z',
  envVars: [{ key: 'A', value: '1', note: 'the a' }, { key: 'B', value: '2', note: null }], tasks: [], ...over,
})
const T = Date.parse('2026-11-30T09:00:00.000Z')
const build = (over: Record<string, unknown>) => ({
  id: 'b-1', appId: 'id-iris', app: 'iris', lane: 'main', prNumber: null,
  sha: '0123456789abcdef0123456789abcdef01234567', strategy: 'auto', resolvedStrategy: 'railpack',
  publish: 'live', requestedBy: 'webhook', actor: null, deliveryId: null, state: 'succeeded', phase: '',
  error: null, detected: { info: { success: true, railpackVersion: '0.9' } }, warnings: [{ code: 'x' }, { code: 'y' }],
  facts: null, checks: null, digest: 'sha256:aa', imageRef: null, sizeBytes: null, timings: {},
  checkRunId: null, deploymentId: null, reported: false, createdAt: T, startedAt: T + 1000, updatedAt: T + 9000, ...over,
})
const builds = [
  build({ id: 'b-3', createdAt: T + 3000, state: 'failed', digest: null }),
  build({ id: 'b-2', createdAt: T + 2000, publish: 'candidate' }),
  build({ id: 'b-1' }),
  build({ id: 'b-p', createdAt: T + 5000, lane: 'pr', prNumber: 4 }),
]
const asNode = (r: any) => ({ ...r, createdAt: new Date(r.createdAt), startedAt: r.startedAt === null ? null : new Date(r.startedAt), updatedAt: new Date(r.updatedAt) })
const latest = builds.filter((b) => b.lane === 'main' && b.state === 'succeeded').sort((a, b) => b.createdAt - a.createdAt)[0]
const overview = { 'id-iris': { summary: display.summarizeBuild(asNode(latest) as never), detection: detect.detectionFromStatus(latest.detected), warningCount: latest.warnings.length } }
const recent = { 'id-iris': [...builds].sort((a, b) => b.createdAt - a.createdAt).slice(0, 10).map((b) => display.summarizeBuild(asNode(b) as never)) }

const dir = mkdtempSync(join(tmpdir(), 'deploys-'))
const line = (o: Record<string, unknown>) => JSON.stringify({ startedAt: '2026-11-30T10:00:00+00:00', finishedAt: '2026-11-30T10:00:20+00:00', app: 'iris', digest: 'aa', previousDigest: '', result: 'ok', durationMs: 20000, http: '200', ...o })
const journal = [
  line({}),
  line({ startedAt: '2026-11-30T11:00:00+00:00', finishedAt: '2026-11-30T11:00:05+00:00', digest: 'sha256:bb', previousDigest: 'aa', result: 'failed', http: '', durationMs: 4999 }),
  line({ result: 'maybe' }),
  line({ previousDigest: null }),
  '{not json',
  line({ startedAt: 'yesterday' }),
  line({ startedAt: '2026-11-29T10:00:00+00:00', finishedAt: '2026-11-29T10:00:01+00:00', digest: 'cc' }),
  line({ startedAt: '2026-11-30T12:00:00+00:00', finishedAt: '2026-11-30T12:00:01+00:00', durationMs: undefined, http: undefined }),
  line({ startedAt: '2026-11-30T12:00:00+00:00', finishedAt: '2026-11-30T12:00:01+00:00' }),
  '   ',
].join('\n') + '\n'
writeFileSync(join(dir, 'iris.log'), journal)

const world = () => ({
  apps: [app({}), app({ id: 'id-loc', name: 'loc', stage: 'lab', postgres: false, egressContainer: null, sourceMode: 'local', hostname: 'loc.custom.test', envVars: [] })],
  overview, recent, builds,
  table: [{ id: 'dep-0', appId: 'id-iris', digest: 'sha256:cc', previousDigest: null, result: 'ok', httpCode: '200', startedAt: Date.parse('2026-11-29T10:00:00Z'), finishedAt: Date.parse('2026-11-29T10:00:01Z'), durationMs: 1000, revision: null, sourceUrl: null, imageCreatedAt: null }],
  minted: 0,
  journal: { iris: journal },
  images: { 'sha256:aa': { revision: 'abcdef0123456789', sourceUrl: 'https://github.com/octo/iris.git', createdAt: '2026-11-30T09:59:00.000Z' }, 'sha256:bb': { revision: '', sourceUrl: 'https://github.com/octo/iris/' } },
  lastDeploy: { iris: 'sha256:bb' },
  operatorSecretApps: ['iris'],
  env: { available: true, takenAt: '2026-12-01T00:00:00.000Z', vars: [
    { key: 'A', origin: 'registry', group: 'app', secret: false, note: 'the a', value: '1' },
    { key: 'TOKEN', origin: 'operator', group: 'secret', secret: true, value: 'hidden' },
    { key: 'C', origin: 'platform', group: 'db', secret: false, value: '' },
  ] },
  activity: [{ ts: '2026-12-01T11:59:58.250Z', line: 'today' }, { ts: '2026-11-03T07:05:09.000Z', line: 'earlier' }],
  calls: [] as unknown[],
})

const SITE = { baseDomain: 'example.test', owner: 'octo', registryHost: 'r.example.test' }
const cases: [string, string, string, string | null][] = [
  ['overview', 'iris', 'overview', null],
  ['overview, controller metrics', 'iris', 'overview', 'app-overview'],
  ['overview, controller volume', 'iris', 'overview', 'app-volume'],
  ['overview, controller everything', 'iris', 'overview', 'app-complete'],
  ['overview, no postgres', 'loc', 'overview', null],
  ['deployments', 'iris', 'deployments', null],
  ['deployments, controller activity', 'iris', 'deployments', 'app-activity'],
  ['deployments, local source', 'loc', 'deployments', null],
  ['access, live', 'iris', 'access', null],
  ['access, lab', 'loc', 'access', null],
  ['access, controller', 'iris', 'access', 'app-access'],
  ['access, controller lab', 'loc', 'access', 'app-access'],
  ['variables', 'iris', 'variables', null],
  ['secrets', 'iris', 'secrets', null],
  ['secrets, no operator file', 'loc', 'secrets', null],
  ['logs', 'iris', 'logs', null],
  ['database', 'iris', 'database', null],
  ['database, controller', 'iris', 'database', 'app-database'],
  ['database, no postgres', 'loc', 'database', null],
  ['tasks', 'iris', 'tasks', null],
  ['vpn', 'iris', 'vpn', null],
  ['vpn, controller', 'iris', 'vpn', 'app-vpn'],
  ['vpn, none', 'loc', 'vpn', null],
  ['unknown tab', 'iris', 'nope', null],
  ['unknown app', 'ghost', 'overview', null],
]
const out: unknown[] = []
for (const [c, name, tab, metric] of cases) {
  g.__w = world()
  const input = { world: structuredClone(g.__w), args: { name, tab, accessWindow: '24h', controllerMetric: metric, now: NOW } }
  const ctx = { prom: { controllerMetric: metric ?? undefined }, site: SITE, env: (k: string) => (k === 'DEPLOY_STATE_DIR' ? dir : undefined) }
  const value = await tabs.loadAppTab(ctx as never, { name, tab, accessWindow: '24h' as never })
  out.push({ op: 'tab', case: c, input, output: { value, calls: w().calls, table: w().table.map((r: any) => r.id) } })
}
for (const x of out) process.stdout.write(JSON.stringify(x) + '\n')
