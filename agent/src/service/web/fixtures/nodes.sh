#!/usr/bin/env bash
# Writes nodes.json: what Node answers for the reads over the `nodes` table
# the controller serves beside it (nodes.rs), computed by the real
# TypeScript in a throwaway node:24 with no network:
#
#   machines.machine_nodes  `listNodes` (lib/repo/nodes.ts), approved only;
#   machine.list            `loadMachines` (lib/dashboard/machines.ts);
#   claude.node_claude      `loadNodeClaude` (lib/dashboard/node-claude.ts);
#   nodes.nodes_change      `nodesChange` (host/apply-flow.ts).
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
const ids = ['0123456789abcdef', '1111222233334444', 'aaaabbbbccccdddd', 'fedcba9876543210', '5555666677778888', '9999000011112222']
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
      providers: { lemonade: { port: 13305, offer: true, models: { 'Qwen3-8B': { alias: 'chat' } } } } },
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
// Names as localeCompare orders them (ICU root), for the collation the
// machine list sorts by.
const names = ['beta', 'Alpha', 'alpha', '_x', '10', '2', '\u00dcn\u00efcode', 'zeta', '\u00e9clair', 'eclair', 'Eclair', 'a-b', 'a b', 'ab', 'Gaming PC', 'gaming-pc', '\u00f1u', 'nz', '\u00f8l', 'oz']
const collation = [...names].sort((a, b) => a.localeCompare(b))
if (bad.length) throw new Error(`answers the wire refuses:\n${bad.join("\n")}`)
process.stdout.write(`${JSON.stringify({ requestId, images, dhcp, collation, cases }, null, 1)}\n`)
TS
echo "wrote $here/nodes.json"
