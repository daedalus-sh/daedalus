#!/usr/bin/env bash
# Writes nodes.json: what Node answers for the reads over the `nodes` table
# the controller serves beside it (nodes.rs), computed by the real
# TypeScript in a throwaway node:24 with no network:
#
#   machines.machine_nodes  `listNodes` (lib/repo/nodes.ts), approved only;
#   machine.list            `loadMachines` (lib/dashboard/machines.ts);
#   claude.node_claude      `loadNodeClaude` (lib/dashboard/node-claude.ts);
#   nodes.nodes_change      `nodesChange` (host/apply-flow.ts);
#   machine.report          `loadNodeSystem` (lib/dashboard/node-system.ts);
#   machines.accessory_system  `loadAccessorySystem`
#                           (lib/dashboard/accessory-system.ts), the feed
#                           reader's replies canned and recorded per case;
#   nodes.provider_models   `fetchProviderModelsFn` (server/nodes.ts), its
#                           validator and handler called as they are.
#
# The rows are written here once as PostgreSQL's `to_jsonb` text (the
# images the history mirror keeps); the database is played from them the
# way drizzle hands rows over (timestamps as `Date`, jsonb parsed), and the
# Rust test seeds a store with the same images. The controller is a set of
# canned answers per case, decoded by the app's own wire decoders.
#
# Every value is made up: no machine, key or address of the box goes in here.
# Run after `app/node_modules` is installed (or name another with
# NODE_MODULES, mounted as an overlay); commit the result with any change to
# either implementation.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/../../../../.." && pwd)"
modules=()
if [ -n "${NODE_MODULES:-}" ]; then
  modules=(-v "$NODE_MODULES:/w/app/node_modules:O")
fi
podman run --rm --network none --log-driver=none -i -v "$repo:/w:ro" "${modules[@]}" -w /w/app \
  -e TZ=UTC -e DATABASE_URL=postgres://none@localhost/none docker.io/library/node:24 \
  bash -ec 'cat >/tmp/nodes.mts; node_modules/.bin/tsx /tmp/nodes.mts' >"$here/nodes.json" <<'TS'
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { registerHooks } from 'node:module'
const g = globalThis as Record<string, any>
const data = (src: string) => ({
  url: `data:text/javascript,${encodeURIComponent(src)}`,
  shortCircuit: true,
})
const byParent: Record<string, Record<string, string>> = {
  '/lib/repo/nodes.ts': {
    'drizzle-orm':
      "export const eq=(c,v)=>({op:'eq',c,v}),ne=(c,v)=>({op:'ne',c,v}),and=(...a)=>({op:'and',a}),or=(...a)=>({op:'or',a}),asc=(c)=>({asc:c}),sql=()=>({op:'sql'})",
    '../../host/dhcp-hosts': 'export const householdMacs=async()=>globalThis.__household()',
  },
  '/lib/dashboard/machines.ts': {
    '../../host/controller/nodes': 'export const lastDesiredSync=()=>globalThis.__sync',
    '../../host/providers/fleet':
      'export const lanDomain=async()=>({domain:globalThis.__lanDomain,assumed:false})',
    '../../host/wg-easy': 'export const wgEasy=()=>globalThis.__wg',
  },
  '/lib/dashboard/node-system.ts': {
    './board-releases': `import * as real from 'file:///w/app/src/lib/dashboard/board-releases.ts'
export * from 'file:///w/app/src/lib/dashboard/board-releases.ts'
export const boardReleases = (id) => real.boardMake(id.vendor) === 'gigabyte' ? real.boardReleases(id)
  : globalThis.__vendor({ feed: 'board', vendor: id.vendor, product: id.product, bios_version: id.biosVersion })`,
    './browser-releases': `export * from 'file:///w/app/src/lib/dashboard/browser-releases.ts'
export const browserLatest = async (kinds, os, arch) => globalThis.__vendor({ feed: 'browsers', kinds, os, arch })`,
    './macos-releases': `export * from 'file:///w/app/src/lib/dashboard/macos-releases.ts'
export const macosReleases = async (os_version, model) => globalThis.__vendor({ feed: 'apple', os: 'macos', os_version, model })`,
    './ios-releases': `export * from 'file:///w/app/src/lib/dashboard/ios-releases.ts'
export const iosReleases = async (os, os_version, model) => globalThis.__vendor({ feed: 'apple', os, os_version, model })`,
  },
  // A server function is its validator and its handler, called as they are.
  '/server/nodes.ts': {
    './fn': `const fn = { validator: (v) => ({ handler: (h) => ({ v, h }) }), handler: (h) => ({ v: (x) => x, h }) }
export const readFn = fn, adminFn = fn, publicFn = fn`,
  },
  // Vite's module list, which no read here consults.
  '/lib/contract/fields.ts': { '../modules/registry': 'export const isModuleId=()=>false' },
  '/host/providers/fleet.ts': {
    '../contract/domains/network': 'export const networkFacts=async()=>({lanDomain:globalThis.__lanDomain})',
  },
}
registerHooks({
  resolve(id, ctx, next) {
    for (const [parent, mocks] of Object.entries(byParent)) {
      if (ctx.parentURL?.endsWith(parent) && id in mocks) return data(mocks[id])
    }
    const r = next(id, ctx)
    // No database: every importer of host/db gets the played rows.
    if (r.url.endsWith('/src/host/db.ts')) return data('export const db={select:(...a)=>globalThis.__db.select(...a)}')
    return r
  },
})
const { ANSWERS, ControllerError } = await import('/w/app/src/host/controller/wire.ts')
const { macsOf } = await import('/w/app/src/host/dhcp-hosts.ts')
const { listNodes } = await import('/w/app/src/lib/repo/nodes.ts')
const { loadMachines } = await import('/w/app/src/lib/dashboard/machines.ts')
const { loadNodeClaude } = await import('/w/app/src/lib/dashboard/node-claude.ts')
const { nodesChange } = await import('/w/app/src/host/apply-flow.ts')
const { loadNodeSystem } = await import('/w/app/src/lib/dashboard/node-system.ts')
const { loadAccessorySystem } = await import('/w/app/src/lib/dashboard/accessory-system.ts')
const { fetchProviderModelsFn } = await import('/w/app/src/server/nodes.ts')
console.error = () => {}
console.warn = () => {}
const requestId = '7d2e9a40-1c3b-4f5e-8a6d-0b9c8e7f6a51'
const reply = (value: unknown) => JSON.stringify({ version: 1, requestId, value: value ?? null })

// PostgreSQL's jsonb text: keys by length, then bytes; ", " and ": ".
const jsonb = (v: unknown): string => {
  if (Array.isArray(v)) return `[${v.map(jsonb).join(', ')}]`
  if (v !== null && typeof v === 'object') {
    const keys = Object.keys(v).sort((a, b) => {
      const [x, y] = [Buffer.from(a), Buffer.from(b)]
      return x.length - y.length || Buffer.compare(x, y)
    })
    return `{${keys.map((k) => `${JSON.stringify(k)}: ${jsonb((v as Record<string, unknown>)[k])}`).join(', ')}}`
  }
  return JSON.stringify(v)
}
// to_jsonb(row) keeps the columns in table order.
const COLUMNS = [
  'id', 'public_key', 'state', 'hostname', 'os', 'arch', 'agent_version', 'mac', 'lan_ip',
  'first_seen_at', 'last_seen_at', 'approved_at', 'approved_by', 'revoked_at', 'policy',
  'policy_changed_by', 'policy_changed_at', 'device',
]
const image = (r: Record<string, unknown>) =>
  `{${COLUMNS.map((c) => `"${c}": ${jsonb(r[c] ?? null)}`).join(', ')}}`
const KEY = (n: number) => n.toString(16).padStart(2, '0').repeat(32)
const ids = ['0123456789abcdef', '1111222233334444', 'aaaabbbbccccdddd', 'fedcba9876543210', '5555666677778888', '9999000011112222', '7777888899990000']
const base = {
  arch: 'x86_64', agent_version: '0.40.1', mac: null, lan_ip: null,
  approved_by: 'admin@example.test', revoked_at: null, policy: {}, policy_changed_by: null,
  policy_changed_at: null, device: null,
}
const rows = [
  {
    ...base, id: ids[0], public_key: KEY(1), state: 'approved', hostname: 'Gaming-PC', os: 'windows',
    mac: 'AA:BB:CC:00:11:22', lan_ip: '10.0.0.20',
    first_seen_at: '2026-10-01T08:00:00.123456+00:00', last_seen_at: '2026-12-16T22:10:05.999999+00:00',
    approved_at: '2026-10-01T08:05:00.5+00:00',
    policy: { name: 'gaming-pc', displayName: '  Gaming PC ', santree: true, '10': 'x', '2': 'y',
      providers: { lemonade: { port: 13305, offer: true, models: { 'Qwen3-8B': { alias: 'chat' }, Kokoro: { offer: false, mode: 'chat' }, 'SD-Turbo': { alias: null, offer: 'x' }, SystemOne: 7, 'bge-reranker': { mode: null, offer: null } } } } },
    policy_changed_by: 'admin@example.test', policy_changed_at: '2026-11-02T09:00:00+00:00',
  },
  {
    ...base, id: ids[1], public_key: KEY(2) + 'zz', state: 'approved', hostname: "Someone's MacBook Pro (2)",
    os: 'macos', arch: 'aarch64', first_seen_at: '2026-10-01T08:00:00.123+00:00',
    last_seen_at: '2026-12-01T00:00:00+00:00', approved_at: '2026-10-02T00:00:00+00:00',
    policy: { displayName: '   ', providers: { lemonade: { offer: false } } },
  },
  {
    ...base, id: ids[2], public_key: KEY(3), state: 'revoked', hostname: 'old-laptop', os: 'linux',
    first_seen_at: '2026-09-30T23:59:59.000001-03:00', last_seen_at: '2026-10-05T12:00:00+00:00',
    approved_at: '2026-10-01T00:00:00+00:00', revoked_at: '2026-10-06T00:00:00+00:00',
    mac: 'de:ad:be:ef:00:01',
  },
  {
    ...base, id: ids[3], public_key: KEY(4), state: 'approved', hostname: 'iPhone', os: 'ios',
    arch: 'arm64', agent_version: '2.1', first_seen_at: '2026-11-11T11:11:11.111111+00:00',
    last_seen_at: '2026-12-15T10:00:00.5+00:00', approved_at: '2026-11-11T11:12:00+00:00',
    device: { model: 'iPhone17,1', osVersion: '26.1', appVersion: '2.1', battery: { percent: 81, charging: false },
      storage: null, memoryBytes: 8e9, at: '2026-12-15T10:00:00.000Z' },
  },
  {
    ...base, id: ids[4], public_key: KEY(5), state: 'approved', hostname: 'Ünïcode Box ’s', os: 'linux',
    first_seen_at: '2026-12-01T00:00:00+00:00', last_seen_at: '2026-12-01T00:00:00+00:00',
    approved_at: '2026-12-01T00:00:01+00:00',
    policy: { name: 'shared-name', providers: { lemonade: { port: 8000, offer: 1 } } },
    device: { accessories: [{ kind: 'watch', name: 'W' }], model: null, at: 'x' },
  },
  {
    ...base, id: ids[5], public_key: KEY(6), state: 'approved', hostname: 'zeta', os: 'linux',
    first_seen_at: '2026-12-01T00:00:00+00:00', last_seen_at: '2026-12-02T00:00:00+00:00',
    approved_at: null, approved_by: null,
  },
  {
    ...base, id: ids[6], public_key: KEY(7), state: 'approved', hostname: 'iPad', os: 'ipados',
    arch: 'arm64', agent_version: '2.1', first_seen_at: '2026-12-03T00:00:00+00:00',
    last_seen_at: '2026-12-10T00:00:00+00:00', approved_at: '2026-12-03T00:00:01+00:00',
    policy: { watchName: '  Wrist  ' },
    device: { model: 'iPad16,3', osVersion: '26.0', appVersion: '2.1', battery: null, storage: null,
      memoryBytes: null, at: '2026-12-10T00:00:00.000Z',
      accessories: [{ kind: 'watch', name: 'Sam’s Apple Watch', model: 'Watch7,5', osVersion: '11.1',
        osBuild: '22S100', battery: { percent: 50, charging: true }, storage: null, at: '2026-12-10T00:00:00.000Z' }] },
  },
]
const images = rows.map(image)
// As drizzle hands them over: camelCase, timestamps as `Date`, jsonb parsed.
const camel = (s: string) => s.replace(/_(.)/g, (_, c: string) => c.toUpperCase())
const DATES = new Set(['first_seen_at', 'last_seen_at', 'approved_at', 'revoked_at', 'policy_changed_at'])
// Postgres orders a timestamptz by its microseconds, which a `Date` drops.
const micros = new WeakMap<object, number>()
const us = (s: string) => {
  const frac = (s.match(/\.(\d+)/)?.[1] ?? '').padEnd(6, '0').slice(0, 6)
  return Date.parse(s.replace(/\.\d+/, '')) * 1000 + Number(frac)
}
const bySeen = (a: any, b: any) =>
  micros.get(a)! - micros.get(b)! || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0)
const played = images.map((t) => {
  const r = JSON.parse(t)
  const row = Object.fromEntries(
    COLUMNS.map((c) => [camel(c), DATES.has(c) && r[c] !== null ? new Date(r[c]) : r[c]]),
  )
  micros.set(row, us(r.first_seen_at))
  return row
})
const col = (c: { name: string }) => camel(c.name)
const test = (c: any, row: any): boolean =>
  c.op === 'eq' ? row[col(c.c)] === c.v : c.op === 'and' ? c.a.every((x: any) => test(x, row)) : true
class Query {
  conds: any[] = []
  ordered = false
  lim: number | null = null
  from() { return this }
  where(c: any) { this.conds.push(c); return this }
  orderBy() { this.ordered = true; return this }
  limit(n: number) { this.lim = n; return this }
  then(ok: any, bad: any) {
    let r = played.filter((row) => this.conds.every((c) => test(c, row)))
    if (this.ordered) {
      r = [...r].sort(bySeen)
    }
    if (this.lim !== null) r = r.slice(0, this.lim)
    return Promise.resolve(r).then(ok, bad)
  }
}
g.__db = { select: () => new Query() }
// The heap's order, as nodesForFile reads it without ORDER BY: the order
// the Rust side lists them in (first seen, then id).
played.sort(bySeen)
const dhcp = "# household\n  AA:bb:cc:00:11:22, phone ,10.0.0.9\n\n01:02:03:04:05:06,set:x\ndhcp-host=de:ad:be:ef:00:02\n#de:ad:be:ef:00:01\n"
g.__household = async () => macsOf(dhcp)
g.__sync = { at: '2026-12-17T00:00:00.000Z', sent: [], skipped: [], answer: null, error: null }

// ── the controller ───────────────────────────────────────────────────────
type Answer = { ok: string } | { err: [string, string] }
type Answers = Record<string, Answer | Record<string, Answer>>
// Every fake answer is checked against the wire decoder: what Node decodes
// must hold what the Rust side is handed, or the case
// would compare a decoder's repair rather than the handler.
const bad: string[] = []
// Key order aside: Node's decoders rebuild objects in their own order.
const canon = (v: unknown): string =>
  JSON.stringify(v, (_k, x) =>
    x && typeof x === 'object' && !Array.isArray(x) ? Object.fromEntries(Object.entries(x).sort(([a], [b]) => (a < b ? -1 : 1))) : x)
const controller = (answers: Answers) => ({
  call: async (m: string, params?: { id?: string }) => {
    let a = answers[m] as any
    if (a === undefined) throw new ControllerError('unsupported' as never, `no ${m} in this case`)
    if (!('ok' in a) && !('err' in a)) a = a[params?.id ?? ''] ?? { err: ['not_found', 'no such machine'] }
    if ('err' in a) throw new ControllerError(a.err[0] as never, a.err[1])
    let v: unknown
    try {
      v = (ANSWERS as any)[m](JSON.parse(a.ok), '')
    } catch (e) {
      bad.push(`${m}: ${(e as Error).message}`)
      throw e
    }
    if (canon(v) !== canon(JSON.parse(a.ok))) bad.push(`${m}: decoder reshaped the answer`)
    return v
  },
})
const fx = (name: string) =>
  JSON.parse(readFileSync(`/w/app/src/host/controller/generated/fixtures/${name}.json`, 'utf8'))
const fxList = fx('nodes.list')
const fxSummary = fxList.nodes[0]
const claudeSummary = (o: Record<string, unknown> = {}) => ({ ...fxSummary.claude, ...o })
const summary = (id: string, o: Record<string, unknown> = {}) => {
  const s: Record<string, unknown> = {}
  for (const k of Object.keys(fxSummary)) s[k] = null
  return {
    ...s, id, fingerprint: 'ab12', state: 'approved', kind: 'agent', connected: false, ...o,
  }
}
const status = { ...fxSummary.status, hostname: 'Gaming-PC', version: '0.41.0' }
const list = JSON.stringify({
  nodes: [
    summary(ids[0], {
      connected: true, last_seen: '2026-12-17T09:59:58.250Z', agent_version: '0.41.0',
      lan_ip: '10.0.0.21', form: 'desktop', status, status_at: '2026-12-17T10:00:00Z',
      claude: claudeSummary({ sessions: 2 }),
    }),
    summary(ids[1], { connected: false, last_seen: '2026-11-01T00:00:00Z', model: 'Mac15,7', status }),
    summary(ids[3], { connected: true, last_seen: null, form: null, model: null, status: null, kind: 'light' }),
    summary('bbbb000011112222', { state: 'pending', hostname: 'Zed' }),
    summary('cccc000011112222', { state: 'pending', hostname: 'alpha box' }),
    summary('dddd000011112222', { state: 'pending' }),
    summary('eeee000011112222', { state: 'revoked', hostname: 'gone' }),
  ],
})
const fxInfo = fx('system.info')
const info = (controllerInfo: unknown, mode = 'controller') =>
  JSON.stringify({
    ...fxInfo, version: '0.41.0', mode, role: { ...fxInfo.role, mode },
    controller: controllerInfo === null ? null : { ...fxInfo.controller, ...(controllerInfo as object) },
  })
const santree = JSON.stringify({ ...fx('santree.status'), version: '0.4.1', live_ptys: 1, connections: [] })
const fxDetail = fx('nodes.get')
const detail = (id: string, o: Record<string, unknown> = {}) =>
  JSON.stringify({
    ...summary(id, o), public_key: KEY(1), hello: null, telemetry: null, telemetry_at: null,
    providers: null, providers_at: null,
  })
const nodeClaude = (id: string) => JSON.stringify({ ...fx('nodes.claude'), id })
const nodeRoster = (id: string) => JSON.stringify({ ...fx('nodes.claude_roster'), id })
void fxDetail

const cases: Record<string, unknown>[] = []
const ctx = (answers: Answers, canPair = true) => ({
  controller: controller(answers),
  env: (k: string) => (k === 'WG_EASY_HOST_ALIAS' && canPair ? 'host.containers.internal' : undefined),
})

// ── machines.machine_nodes and machine.list ──────────────────────────────
const listCases: Record<string, { answers: Answers; canPair?: boolean; lanDomain?: string }> = {
  ok: {
    answers: {
      'nodes.list': { ok: list },
      'system.info': {
        ok: info({ fingerprint: 'SHA256:abc', advertise: ['box.lan:7443', 'x:1'], rotation: null }),
      },
      'santree.status': { ok: santree },
      // Two runs that may or may not have run: a forward, and a crash
      // between steps (no step, no time).
      'machines.unknown': {
        ok: JSON.stringify({
          runs: [
            {
              run: 9, by: 'admin', operation: 'nodes.revoke_node', target: ids[0],
              step: '{"method":"nodes.command","step":"forward"}',
              since: '2026-12-17T10:00:00.000000+00:00',
            },
            { run: 4, by: 'node', operation: 'nodes.approve', target: 'ffff000011112222', step: null, since: '' },
          ],
        }),
      },
    },
  },
  listError: {
    answers: {
      'nodes.list': { err: ['unavailable', 'the registry is busy'] },
      'system.info': { ok: info({ fingerprint: 'f', advertise: [], rotation: { from_public_key: KEY(2), from_fingerprint: 'aa:bb', started_at: '2026-12-16T00:00:00Z', retires_at: '2026-12-20T00:00:00Z', old_key_connections: 1 } }) },
      'santree.status': { err: ['unsupported', 'none'] },
    },
    canPair: false,
    lanDomain: 'home.arpa',
  },
  nodeMode: {
    answers: {
      'nodes.list': { ok: JSON.stringify({ nodes: [] }) },
      'system.info': { ok: info(null, 'node') },
      'santree.status': { err: ['unavailable', 'the session host did not answer'] },
    },
  },
  infoError: {
    answers: {
      'nodes.list': { ok: list },
      'system.info': { err: ['internal', 'could not read'] },
      'santree.status': { ok: santree },
    },
  },
}
for (const [name, c] of Object.entries(listCases)) {
  g.__lanDomain = c.lanDomain ?? 'lan'
  g.__wg = c.canPair === false ? null : {}
  const nodes = (await listNodes(ctx(c.answers) as never)).filter((n) => n.state === 'approved')
  cases.push({ op: 'machines.machine_nodes', name, answers: c.answers, reply: reply(nodes) })
  const machines = await loadMachines(ctx(c.answers, c.canPair !== false) as never)
  cases.push({
    op: 'machine.list', name, answers: c.answers, lanDomain: g.__lanDomain,
    canPair: c.canPair !== false, reply: reply(machines),
  })
}

// ── claude.node_claude ───────────────────────────────────────────────────
const claudeCases: Record<string, { id: string; answers: Answers }> = {
  full: {
    id: ids[0],
    answers: {
      'nodes.get': { [ids[0]]: { ok: detail(ids[0], { connected: true, status, last_seen: '2026-12-17T09:59:58.250Z' }) } },
      'nodes.claude': { ok: nodeClaude(ids[0]) },
      'nodes.claude_roster': { ok: nodeRoster(ids[0]) },
    },
  },
  failing: {
    id: ids[0],
    answers: {
      'nodes.get': { [ids[0]]: { ok: detail(ids[0], { connected: true, status }) } },
      'nodes.claude': { err: ['unavailable', 'the machine did not answer'] },
      'nodes.claude_roster': { err: ['not_found', 'no such machine'] },
    },
  },
  noStatus: {
    id: ids[1],
    answers: { 'nodes.get': { [ids[1]]: { ok: detail(ids[1], { connected: true }) } } },
  },
  offline: {
    id: ids[1],
    answers: { 'nodes.get': { [ids[1]]: { ok: detail(ids[1]) } } },
  },
  unheard: { id: ids[2], answers: { 'nodes.get': {} } },
  unasked: { id: ids[3], answers: { 'nodes.get': { [ids[3]]: { err: ['busy', 'too many requests'] } } } },
  noRow: { id: 'abcdefabcdefabcd', answers: { 'nodes.get': {} } },
}
for (const [name, c] of Object.entries(claudeCases)) {
  const value = await loadNodeClaude(ctx(c.answers) as never, c.id)
  cases.push({ op: 'claude.node_claude', name, input: { id: c.id }, answers: c.answers, reply: reply(value) })
}

// ── nodes.nodes_change ───────────────────────────────────────────────────
const wanted = (await import('/w/app/src/lib/repo/nodes.ts')).nodesForFile
const { renderNodesFile } = await import('/w/app/src/lib/nodes-file.ts')
const current = renderNodesFile(await wanted())
const { createHash } = await import('node:crypto')
const sha = (t: string) => createHash('sha256').update(t, 'utf8').digest('hex')
const envelope = (data: unknown) => JSON.stringify({ daedalusExport: 1, schemaVersion: 1, generatedAt: 'x', data })
const changed = JSON.stringify({
  schemaVersion: 1,
  nodes: [
    { id: ids[0], name: 'old-name', os: 'windows', providers: {} },
    { id: ids[4], name: 'shared-name', os: 'linux', providers: { lemonade: { port: 8000 }, vllm: { port: 1 } } },
    { id: 'ffff000011112222', name: 'departed', os: 'linux' },
  ],
})
const changeCases: Record<string, { committed: string | null | 'dir'; export?: string }> = {
  legacyEqual: { committed: current },
  legacyChanged: { committed: changed },
  legacyMissing: { committed: null },
  legacyGarbage: { committed: '{"schemaVersion":1,"nodes":[{"id":1}]}' },
  legacyNotJson: { committed: 'not json' },
  legacyNullNodes: { committed: '{"schemaVersion":1,"nodes":null}' },
  legacyBadName: { committed: '{"schemaVersion":1,"nodes":[{"id":"a","name":"Bad Name","os":"linux"}]}' },
  legacyVersion2: { committed: '{"schemaVersion":2,"nodes":[]}' },
  unreadable: { committed: 'dir' },
  coreBuilt: { committed: current, export: envelope({ writer: 'core', built: { sha256: sha(current), nodes: [] } }) },
  coreBehind: { committed: changed, export: envelope({ writer: 'core', built: { sha256: null, nodes: [] } }) },
  coreMoved: {
    committed: current,
    export: envelope({ writer: 'core', built: { sha256: 'old', nodes: JSON.parse(changed).nodes } }),
  },
  coreBadBuilt: {
    committed: current,
    export: envelope({ writer: 'core', built: { sha256: null, nodes: [{ id: 'x', name: 'x' }] } }),
  },
  exportUndecodable: { committed: changed, export: envelope({ writer: 'other' }) },
  exportVersion: { committed: current, export: JSON.stringify({ daedalusExport: 1, schemaVersion: 9, data: { writer: 'core' } }) },
}
let n = 0
for (const [name, c] of Object.entries(changeCases)) {
  const root = `/tmp/change-${n++}`
  mkdirSync(`${root}/site`, { recursive: true })
  mkdirSync(`${root}/export`, { recursive: true })
  if (c.committed === 'dir') mkdirSync(`${root}/site/nodes.json`)
  else if (c.committed !== null) writeFileSync(`${root}/site/nodes.json`, c.committed)
  if (c.export !== undefined) writeFileSync(`${root}/export/nodes.json`, c.export)
  process.env.SITE_PATH = `${root}/site`
  process.env.EXPORT_DIR = `${root}/export`
  const r = await nodesChange()
  cases.push({
    op: 'nodes.nodes_change', name, committed: c.committed, export: c.export ?? null,
    reply: reply(r.changed ? r.fields : []),
  })
}
// ── machine.report and machines.accessory_system ─────────────────────────
// What the reader answers is canned: each call Node makes is recorded as the
// question the controller asks the reader, with the reply as the reader
// writes it (keys sorted). A Gigabyte board is Node's own read of the boards
// directory.
const sorted = (v: unknown): string => canon(v)
let asked: { request: unknown; reply: string | null }[] = []
let fail: string | null = null
const CHECKED = '2026-12-17T01:00:00.000Z'
const canned = (r: any): unknown => {
  if (r.feed === 'board') {
    return {
      make: 'msi', source: 'https://download.msi.com/bos_exe/mb/7E02v*.zip',
      releases: [{ version: '1.H0', date: '2024-01-02', notes: ['Fixes'], url: 'https://u/1', sizeBytes: 123 }],
      running: '1.G0', behind: null, checkedAt: CHECKED, note: null, error: null,
    }
  }
  if (r.feed === 'browsers') {
    return r.kinds.map((k: string) => ({ kind: k, latest: '131.0', publishedAt: null, source: 's', error: null }))
  }
  const notes = [{ area: 'General', kind: 'fix', items: ['one'] }]
  if (r.os === 'macos') {
    return {
      running: { version: '26.1', build: '25B78', name: 'Tahoe' },
      line: [{ version: '26.2', name: 'Tahoe', build: '25C56', date: '2026-12-10', securityUrl: 'https://s',
        cves: 3, securityNote: null, notesUrl: 'https://n', notes }],
      next: null, checkedAt: CHECKED, source: 'https://support.apple.com/en-us/100100', error: null,
    }
  }
  return {
    os: r.os, current: { version: r.os_version.split(' ')[0], build: null }, latest: '27.0', behind: 1,
    releases: [{ version: '27.0', build: null, date: '2026-12-01', notesUrl: null, securityUrl: 'https://s',
      cves: null, summary: 'one fix', notes }],
    checkedAt: CHECKED, source: 'https://support.apple.com/en-us/100100', error: null,
  }
}
g.__vendor = async (q: Record<string, unknown>) => {
  const request = { op: 'vendor', ...q }
  if (fail === q.feed) {
    asked.push({ request, reply: null })
    throw new Error('the reader gave no answer')
  }
  const v = canned(request)
  asked.push({ request, reply: sorted(v) })
  return JSON.parse(JSON.stringify(v))
}
const fxTel = fx('telemetry.get').telemetry
const TELEMETRY = ['sampled_at', 'machine', 'os', 'cpu', 'memory', 'disks', 'drives', 'gpus', 'temperatures',
  'network', 'battery', 'accessories', 'processes', 'process_count', 'services', 'service_count', 'browsers',
  'apps', 'app_count', 'updates', 'errors']
const telemetry = (o: Record<string, unknown>) => {
  const all: Record<string, unknown> = { ...fxTel, ...o, machine: { ...fxTel.machine, ...(o.machine as object) } }
  return Object.fromEntries(TELEMETRY.filter((k) => k in all).map((k) => [k, all[k]]))
}
const browser = (kind: string) => ({ name: kind, kind, version: '130.0', channel: null, path: null, running: false, default_browser: false })
const disk = (mount: string, total: number | null) => ({ mount, name: null, fs: null, total_bytes: total, used_bytes: null, free_bytes: total === null ? null : 7, kind: null })
const watch = (o: Record<string, unknown>) => ({
  kind: 'watch', name: 'Watch', model: 'Watch7,5', os_name: 'watchOS', os_version: 'watchOS 11.2', os_build: '22S200',
  battery: { percent: 40, charging: false, health_pct: null, cycles: null, condition: null, low_power: null },
  storage_total_bytes: 32, storage_free_bytes: null, sampled_at: '2026-12-17T08:00:00Z', ...o,
})
const withDetail = (id: string, o: Record<string, unknown>, extra: Record<string, unknown>) =>
  JSON.stringify({ ...JSON.parse(detail(id, o)), ...extra })
const pcTel = telemetry({
  machine: { manufacturer: 'Micro-Star International Co., Ltd.', model: 'MS-7E02', board_manufacturer: null,
    board_product: 'PRO B760M-P DDR4 (MS-7E02)', bios_version: '1.G0', bios_date: '01/02/2024' },
  browsers: [browser('chrome'), browser('edge'), browser('chrome')],
})
const gigaTel = (bios: string) => telemetry({
  machine: { manufacturer: 'To Be Filled', board_manufacturer: 'Gigabyte Technology Co., Ltd.',
    board_product: ' B650 AORUS ELITE AX ', bios_version: bios, bios_date: '12/21/2023' },
})
const macStatus = { ...status, os: 'macos', os_version: '26.1 (25B78)' }
const macTel = telemetry({ machine: { model: 'Mac15,7', target: 'J514sAP' }, browsers: [browser('brave')] })
const phoneStatus = { ...status, os: 'ios', os_version: '26.2' }
const phoneTel = telemetry({
  disks: [disk('/', 128), disk('/private', 256)],
  accessories: [watch({}), watch({ kind: 'unknown' }), watch({ name: null, sampled_at: 'not a date', battery: null, storage_total_bytes: null, os_version: '  ' })],
})
const snapshot = JSON.stringify({
  version: 1, fetchedAt: '2026-12-16T00:00:00Z', url: 'u',
  rows: [
    { version: 'FA4', date: '2024-01-01', sizeBytes: 15000000.5, notes: ['n1', 3], url: 'https://x' },
    { version: 'FA2', date: '2023-06-01', sizeBytes: null, notes: [], url: null },
    { version: 5 },
  ],
  error: null,
})
const GIGA_PAGE = 'gigabyte-b650-aorus-elite-ax-rev-12.json'
type SystemCase = {
  op: string; input: unknown; answers: Answers; boards?: Record<string, string>; fail?: string
}
const all = { board: true, browsers: true, macos: true, ios: true }
const systemCases: Record<string, SystemCase> = {
  pc: {
    op: 'machine.report', input: { id: ids[0], ...all, extra: 1 },
    answers: { 'nodes.get': { [ids[0]]: { ok: withDetail(ids[0], { connected: true, status }, { telemetry: pcTel, telemetry_at: 'x', providers: [] }) } } },
  },
  pcNoFlags: {
    op: 'machine.report', input: { id: ids[0], board: 1, browsers: 'true' },
    answers: { 'nodes.get': { [ids[0]]: { ok: withDetail(ids[0], { connected: true, status }, { telemetry: pcTel }) } } },
  },
  gigabyte: {
    op: 'machine.report', input: { id: ids[5], board: true },
    answers: { 'nodes.get': { [ids[5]]: { ok: withDetail(ids[5], { connected: true, status }, { telemetry: gigaTel('FA4') }) } } },
    boards: { [GIGA_PAGE]: snapshot },
  },
  gigabyteGone: {
    op: 'machine.report', input: { id: ids[5], board: true },
    answers: { 'nodes.get': { [ids[5]]: { ok: withDetail(ids[5], { connected: true, status }, { telemetry: gigaTel('FA3c') }) } } },
    boards: { [GIGA_PAGE]: snapshot },
  },
  gigabyteUnread: {
    op: 'machine.report', input: { id: ids[5], board: true },
    answers: { 'nodes.get': { [ids[5]]: { ok: withDetail(ids[5], { connected: true, status }, { telemetry: gigaTel('F15') }) } } },
  },
  mac: {
    op: 'machine.report', input: { id: ids[1], ...all },
    answers: { 'nodes.get': { [ids[1]]: { ok: withDetail(ids[1], { connected: true, status: macStatus }, { telemetry: macTel }) } } },
  },
  macFails: {
    op: 'machine.report', input: { id: ids[1], macos: true }, fail: 'apple',
    answers: { 'nodes.get': { [ids[1]]: { ok: withDetail(ids[1], { connected: true, status: macStatus }, { telemetry: macTel }) } } },
  },
  phone: {
    op: 'machine.report', input: { id: ids[3], ...all },
    answers: { 'nodes.get': { [ids[3]]: { ok: withDetail(ids[3], { connected: true, status: phoneStatus }, { telemetry: phoneTel }) } } },
  },
  phoneAway: { op: 'machine.report', input: { id: ids[3], ios: true }, answers: { 'nodes.get': {} } },
  phoneStatusOnly: {
    op: 'machine.report', input: { id: ids[6], ios: true },
    answers: { 'nodes.get': { [ids[6]]: { ok: withDetail(ids[6], { connected: true, status: { ...phoneStatus, os_version: '' } }, {}) } } },
  },
  noStatus: { op: 'machine.report', input: { id: ids[4] }, answers: { 'nodes.get': { [ids[4]]: { ok: detail(ids[4], { connected: true }) } } } },
  noTelemetry: { op: 'machine.report', input: { id: ids[4], board: true }, answers: { 'nodes.get': { [ids[4]]: { ok: detail(ids[4], { status }) } } } },
  busy: { op: 'machine.report', input: { id: ids[4] }, answers: { 'nodes.get': { [ids[4]]: { err: ['busy', 'too many requests'] } } } },
  noRow: { op: 'machine.report', input: { id: 'abcdefabcdefabcd' }, answers: { 'nodes.get': {} } },
  watchLive: {
    op: 'machines.accessory_system', input: { id: `${ids[6]}.watch`, releases: true },
    answers: { 'nodes.get': { [ids[6]]: { ok: withDetail(ids[6], { connected: true, status: phoneStatus }, { telemetry: phoneTel }) } } },
  },
  watchKept: { op: 'machines.accessory_system', input: { id: `${ids[6]}.watch`, releases: true }, answers: { 'nodes.get': {} } },
  watchNoReleases: { op: 'machines.accessory_system', input: { id: `${ids[6]}.watch` }, answers: { 'nodes.get': {} } },
  watchOfPhoneWithout: { op: 'machines.accessory_system', input: { id: `${ids[3]}.watch` }, answers: { 'nodes.get': {} } },
  watchOfDesktop: { op: 'machines.accessory_system', input: { id: `${ids[4]}.watch` }, answers: { 'nodes.get': {} } },
}
for (const [name, c] of Object.entries(systemCases)) {
  const root = `/tmp/system-${name}`
  mkdirSync(root, { recursive: true })
  for (const [file, text] of Object.entries(c.boards ?? {})) writeFileSync(`${root}/${file}`, text)
  process.env.BOARDS_DIR = root
  asked = []
  fail = c.fail ?? null
  const sys = { controller: controller(c.answers).call ? controller(c.answers) : null, prom: {
    controllerMetric: 'node-cpu', quote: (s: string) => JSON.stringify(s), series: async () => [] } }
  const i = c.input as any
  let value: unknown
  let failed = false
  try {
    value = c.op === 'machine.report'
      ? await loadNodeSystem(sys as never, i.id, { board: i.board === true, browsers: i.browsers === true, macos: i.macos === true, ios: i.ios === true })
      : await loadAccessorySystem(sys as never, i.id, { releases: i.releases === true })
  } catch {
    failed = true
  }
  cases.push({
    op: c.op, name, input: c.input, answers: c.answers, boards: c.boards ?? {}, vendor: asked,
    reply: failed ? null : reply(value),
  })
}

// ── nodes.provider_models ────────────────────────────────────────────────
// The controller's providers document, as the fixture's report with what
// each case changes. A received_at in the future is never stale on either
// clock; one long past is stale on both (the minutes are each side's own).
const fxProviders = fx('nodes.providers')
const fxReport = fxProviders.providers[0]
const report = (o: Record<string, unknown> = {}) => ({ ...fxReport, ...o })
const providers = (id: string, o: Record<string, unknown>) =>
  ({ ok: JSON.stringify({ ...fxProviders, id, received_at: '2999-01-01T00:00:00Z', ...o }) })
const catalog = [
  { id: 'Qwen3-8B', labels: ['tool-calling', 'vision'], downloaded: true, size_gb: 5.25, recipe: 'llamacpp' },
  { id: 'Gemma-4-12b-it-GGUF', labels: ['reasoning'], downloaded: false, size_gb: null, recipe: null },
  { id: 'nomic-embed-text-v2-moe-GGUF', labels: ['embeddings'], downloaded: true, size_gb: 0.5, recipe: 'llamacpp' },
  { id: 'Whisper-Large-v3', labels: ['transcription'], downloaded: true, size_gb: 1, recipe: 'whispercpp' },
  { id: 'Kokoro', labels: ['tts'], downloaded: true, size_gb: 0.3, recipe: 'kokoro' },
  { id: 'SD-Turbo', labels: ['image', 'edit'], downloaded: true, size_gb: 2, recipe: 'sd-cpp' },
  { id: 'Flux-Kontext', labels: ['edit'], downloaded: true, size_gb: 2, recipe: 'sd-cpp' },
  { id: 'bge-reranker', labels: ['reranking'], downloaded: true, size_gb: 0.2, recipe: 'llamacpp' },
  { id: 'SystemOne', labels: ['systemone', 'classification'], downloaded: true, size_gb: 0.1, recipe: 'flm' },
]
const loaded = [{ id: 'Qwen3-8B', device: 'gpu', max_context: 32768, pinned: false }]
const lemonade = (o: Record<string, unknown> = {}) => report({ models: catalog, loaded, ...o })
const modelCases: Record<string, { input: unknown; answers: Answers }> = {
  serving: { input: { id: ids[0], kind: 'lemonade' }, answers: { 'nodes.providers': providers(ids[0], { providers: [report({ kind: 'unknown' }), lemonade({ error: 'one model failed to load' })] }) } },
  noPolicy: { input: { id: ids[1], kind: 'lemonade', extra: 1 }, answers: { 'nodes.providers': providers(ids[1], { providers: [lemonade()], received_at: null }) } },
  oddPolicy: { input: { id: ids[4], kind: 'lemonade' }, answers: { 'nodes.providers': providers(ids[4], { providers: [lemonade()] }) } },
  offline: { input: { id: ids[0], kind: 'lemonade' }, answers: { 'nodes.providers': providers(ids[0], { connected: false, providers: [lemonade()] }) } },
  stale: { input: { id: ids[0], kind: 'lemonade' }, answers: { 'nodes.providers': providers(ids[0], { providers: [lemonade()], received_at: '2020-01-01T00:00:00Z' }) } },
  stopped: { input: { id: ids[0], kind: 'lemonade' }, answers: { 'nodes.providers': providers(ids[0], { providers: [lemonade({ running: false, error: null })] }) } },
  stoppedSaying: { input: { id: ids[0], kind: 'lemonade' }, answers: { 'nodes.providers': providers(ids[0], { providers: [lemonade({ running: false, error: 'crashed' })] }) } },
  noCatalog: { input: { id: ids[0], kind: 'lemonade' }, answers: { 'nodes.providers': providers(ids[0], { providers: [lemonade({ models: null, error: null })] }) } },
  noReport: { input: { id: ids[0], kind: 'lemonade' }, answers: { 'nodes.providers': providers(ids[0], { providers: null }) } },
  noneOfKind: { input: { id: ids[0], kind: 'lemonade' }, answers: { 'nodes.providers': providers(ids[0], { providers: [report({ kind: 'unknown' })] }) } },
  unasked: { input: { id: ids[0], kind: 'lemonade' }, answers: { 'nodes.providers': { err: ['busy', 'too many requests'] } } },
  subgen: { input: { id: ids[0], kind: 'subgen' }, answers: {} },
  phone: { input: { id: ids[3], kind: 'lemonade' }, answers: {} },
  revoked: { input: { id: ids[2], kind: 'lemonade' }, answers: {} },
  noRow: { input: { id: 'abcdefabcdefabcd', kind: 'lemonade' }, answers: {} },
  badKind: { input: { id: ids[0], kind: 'ollama' }, answers: {} },
  badId: { input: { id: 'ABCDEF', kind: 'lemonade' }, answers: {} },
  notAnObject: { input: [ids[0]], answers: {} },
}
g.__lanDomain = 'lan'
for (const [name, c] of Object.entries(modelCases)) {
  const context = {
    ctx: async () => ({
      controller: controller(c.answers),
      modules: { enabled: () => true },
      store: { read: async () => ({ subgen: { offer: true } }) },
      hosts: { service: (s: string) => `http://${s}:9000` },
      site: { baseDomain: 'example.test' },
    }),
  }
  const fn = fetchProviderModelsFn as unknown as { v: (x: unknown) => unknown; h: (a: unknown) => Promise<unknown> }
  let value: unknown
  let failed = false
  try {
    value = await fn.h({ data: fn.v(c.input), context })
  } catch {
    failed = true
  }
  cases.push({ op: 'nodes.provider_models', name, input: c.input, answers: c.answers, reply: failed ? null : reply(value) })
}

// Names as localeCompare orders them (ICU root), for the collation the
// machine list sorts by.
const names = ['beta', 'Alpha', 'alpha', '_x', '10', '2', '\u00dcn\u00efcode', 'zeta', '\u00e9clair', 'eclair', 'Eclair', 'a-b', 'a b', 'ab', 'Gaming PC', 'gaming-pc', '\u00f1u', 'nz', '\u00f8l', 'oz']
const collation = [...names].sort((a, b) => a.localeCompare(b))
if (bad.length) throw new Error(`answers the wire refuses:\n${bad.join("\n")}`)
process.stdout.write(`${JSON.stringify({ requestId, images, dhcp, collation, cases }, null, 1)}\n`)
TS
echo "wrote $here/nodes.json"
