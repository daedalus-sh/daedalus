#!/usr/bin/env bash
# Writes aoe.json: what Node answers for the Age of Empires tab's reads the
# controller serves beside it (frames/aoe.rs), computed by the real
# TypeScript in a throwaway node:24 with no network:
#
#   aoe.now      `readLive` (core/aoe/read.ts) over `ingest`'s memory
#                (core/aoe/ingest.ts) and the tables;
#   aoe.history  `readGames`;
#   aoe.match    `readGame`, through `fetchAoeGameFn`'s validator.
#
# The tables are the copy's: aoe_clients, aoe_games, aoe_ops, aoe_names and
# nodes, written once as PostgreSQL's `to_jsonb` text and read back as
# drizzle hands them over. The datasets are what `fetch` answers for
# core/aoe/catalogue.ts's three URLs; `tables` is the feed reader's reply
# for them (edge/src/feed/catalogues.rs `aoe_names`, whose own test checks
# it against this file). The bus lines are written as the controller's
# serde_json writes them (keys sorted).
#
# Every value is made up. Run after `app/node_modules` is installed (or name
# another with NODE_MODULES, mounted as an overlay); commit the result with
# any change to either implementation.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/../../../../.." && pwd)"
modules=()
if [ -n "${NODE_MODULES:-}" ]; then
  modules=(-v "$NODE_MODULES:/w/app/node_modules:O")
fi
podman run --rm --network none --log-driver=none -i -v "$repo:/w:ro" "${modules[@]}" -w /w/app \
  -e TZ=UTC docker.io/library/node:24 \
  bash -ec 'cat >/tmp/aoe.mts; node_modules/.bin/tsx /tmp/aoe.mts' >"$here/aoe.json" <<'TS'
import { registerHooks } from 'node:module'
const g = globalThis as Record<string, any>
const data = (src: string) => ({ url: `data:text/javascript,${encodeURIComponent(src)}`, shortCircuit: true })
// The tables: read from the images below, every write dropped.
const repo = `const T = globalThis.__tables
export const putClient=async()=>{}, putGame=async()=>{}, putOps=async()=>{}, putName=async()=>{}, prune=async()=>0
export const readClients=async()=>T.clients
export const getGame=async(key)=>T.games.find((r)=>r.key===key)
export const opsOf=async(key)=>T.ops.filter((r)=>r.key===key).sort((a,b)=>a.first-b.first).flatMap((r)=>r.ops)
export const listGames=async(limit)=>[...T.games].sort((a,b)=>(b.startedAt??b.updatedAt)-(a.startedAt??a.updatedAt)).slice(0,limit).map(({lobby,...r})=>r)
export const sizes=async()=>[{table:'aoe_ops',bytes:8192,rows:2},{table:'aoe_games',bytes:16384,rows:2},{table:'aoe_clients',bytes:8192,rows:1}]
export const taughtNames=async()=>T.names`
const byParent: Record<string, Record<string, string>> = {
  '/core/aoe/read.ts': { '../../lib/repo/nodes': 'export const allNodeRows=async()=>globalThis.__nodeRows' },
  '/server/aoe.ts': {
    './fn': `const fn = { validator: (v) => ({ handler: (h) => ({ v, h }) }), handler: (h) => ({ v: (x) => x, h }) }
export const readFn = fn, adminFn = fn, publicFn = fn`,
  },
}
registerHooks({
  resolve(id, ctx, next) {
    for (const [parent, mocks] of Object.entries(byParent)) {
      if (ctx.parentURL?.endsWith(parent) && id in mocks) return data(mocks[id])
    }
    const r = next(id, ctx)
    if (r.url.endsWith('/src/lib/repo/aoe.ts')) return data(repo)
    return r
  },
})
console.error = () => {}
console.warn = () => {}
console.info = () => {}
const requestId = '3c1d2e4f-5a6b-4c7d-8e9f-0a1b2c3d4e5f'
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
const serde = (v: unknown): string =>
  JSON.stringify(v, (_k, x) =>
    x && typeof x === 'object' && !Array.isArray(x)
      ? Object.fromEntries(Object.entries(x).sort(([a], [b]) => Buffer.compare(Buffer.from(a), Buffer.from(b))))
      : x)
const image = (row: Record<string, unknown>) =>
  `{${Object.keys(row).map((c) => `"${c}": ${jsonb(row[c])}`).join(', ')}}`

const A = '0123456789abcdef', B = 'fedcba9876543210', C = '1111222233334444'

// ── the datasets and the reader's tables ──
const RAW = 'https://raw.githubusercontent.com/SiegeEngineers'
const URLS = [
  `${RAW}/aoc-reference-data/master/data/datasets/100.json`,
  `${RAW}/aoe2techtree/master/data/data.json`,
  `${RAW}/aoe2techtree/master/data/locales/en/strings.json`,
]
const datasets = [
  {
    objects: { '83': 'Villager', '4': 'Archer', '70': { name: 'Knight' }, '12': { id: 12 }, '79': '' },
    technologies: { '101': 'Feudal Age', '102': 'Castle Age', '22': 'Loom' },
    civilizations: { '1': 'Britons', '2': 'Franks' },
    maps: { '9': 'Arabia' },
    terrain: { '0': { colors: { level: '#339727' } }, '1': { colors: { level: '#30a3d6' } }, '2': { colors: {} } },
  },
  {
    data: {
      Unit: { '1790': { LanguageNameId: 5001, Cost: { Food: 60, Gold: 20 }, TrainTime: 12 }, '83': { LanguageNameId: 1 } },
      Building: { '70': { LanguageNameId: 2 } },
      Tech: { '907': { LanguageNameId: 7, Cost: { Wood: 100 }, ResearchTime: 30 } },
    },
  },
  { '14001': 'Shrivamsha Rider', '9007': 'New Tech', '9001': 'Tree Villager' },
]
const text = (v: any): string | undefined =>
  typeof v === 'string' ? v : v && typeof v === 'object' && typeof v.name === 'string' ? v.name : undefined
const named = (section: any) =>
  Object.fromEntries(Object.entries(section ?? {}).flatMap(([k, v]) => (text(v) === undefined ? [] : [[k, text(v)]])))
const group = (rows: any, tech: boolean) =>
  Object.fromEntries(
    Object.entries(rows ?? {}).map(([k, r]: [string, any]) => {
      const sid = r?.LanguageNameId
      const name = typeof sid === 'number' ? (text((datasets[2] as any)[String(sid + 9000)]) ?? null) : null
      const c = r?.Cost ?? {}
      const n = (v: unknown) => (typeof v === 'number' && Number.isFinite(v) ? v : 0)
      return [k, [name, n(c.Food), n(c.Wood), n(c.Gold), n(c.Stone), n(tech ? r?.ResearchTime : r?.TrainTime)]]
    }),
  )
const [ref, tree] = datasets as any[]
const tables = {
  whole: true,
  objects: named(ref.objects),
  techs: named(ref.technologies),
  civs: named(ref.civilizations),
  maps: named(ref.maps),
  terrain: Object.fromEntries(
    Object.entries(ref.terrain).flatMap(([k, v]: [string, any]) =>
      typeof v?.colors?.level === 'string' ? [[k, v.colors.level]] : [],
    ),
  ),
  unit: group(tree.data.Unit, false),
  building: group(tree.data.Building, false),
  tech: group(tree.data.Tech, true),
}
g.fetch = async (url: string) => {
  const i = URLS.indexOf(url)
  return { ok: i >= 0, status: i >= 0 ? 200 : 404, json: async () => datasets[i] }
}

// ── the copy's rows ──
const lobby = (gameId: string, mapId: number, owner: number) => ({
  gameId, owner, startedAt: 1_765_000_000, version: '101.103', build: 166_000, file: 'rec.aoe2record',
  players: [
    { player_number: 1, name: 'Me', civ_id: 1, color_id: 1, player_type: 2, profile_id: 7 },
    { player_number: 2, name: 'Rival', civ_id: 99, color_id: 2, player_type: 4 },
    { player_number: 3, name: 'Third', civ_id: 50, color_id: 3, player_type: 2, resolved_team_id: 2 },
  ],
  settings: { resolved_map_id: mapId, speed: 1.5, ranked: mapId === 9, matchmaking: false, 'z-last': [1, { b: 2, a: 1 }] },
  map: { width: 120, height: 120, terrain: Buffer.from([0, 1, 2, 0, 5, 1]).toString('base64').replace(/=+$/, ''), elevation: 'AAE', palette: 'old' },
})
const clients = [
  { node_id: B, at: '2026-12-16T20:00:00.123456+00:00', body: { found: false, dirs: [], looked: ['C:/x', 7], recordings: 0, error: 'no recordings folder', dropped: 1, playing: null } },
  { node_id: A, at: '2026-12-15T10:00:00+00:00', body: { found: false, playing: { key: 'g0' } } },
]
const games = [
  {
    key: 'g0', node_id: B, started_at: null, ended_at: '2026-12-15T11:00:00.5+00:00', updated_at: '2026-12-15T11:00:01+00:00',
    lobby: lobby('g0', 9, 2), status: { live: false, ended: true, clock: 1_200_000, ops: 4, bytes: 999, holding: false, lost: null },
    summary: { map: 'old map', mapId: 9, duration: 5, players: [{ civ: 'old', civId: 1, name: 'x' }, { name: 'y', civ: 'keep' }, { civId: 99, name: 'z' }, { name: 'w' }] },
    ops: 4,
  },
  {
    key: 'g1', node_id: C, started_at: '2026-12-17T09:00:00+00:00', ended_at: null, updated_at: '2026-12-17T09:30:00+00:00',
    lobby: lobby('g1', 77, 1), status: { live: true, ended: false, clock: 100, ops: 1, bytes: 10, holding: false, lost: null },
    summary: { mapId: 77, map: 'map 77' },
    ops: 1,
  },
]
const g0ops = [
  { first: 2, ops: [{ i: 2, t: 70_000, k: 'research', p: 2, tech: 101 }, { i: 3, t: 1_200_000, k: 'end', leaderboards: [{ players: [{ p: 1, rating: 1210, rank: 2 }, { p: 2 }] }] }] },
  { first: 0, ops: [{ i: 0, t: 1000, k: 'queue', p: 1, unit: 83 }, { i: 1, t: 60_500, k: 'resign', p: 1 }] },
]
const g1ops = [
  { i: 0, t: 500, k: 'view', p: 1 },
  { i: 1, t: 1000, k: 'queue', p: 1, unit: 83, amount: 3 },
  { i: 2, t: 2000, k: 'queue', p: 1, unit: 4, amount: 5 },
  { i: 3, t: 2500, k: 'queue', p: 1, unit: 1790 },
  { i: 4, t: 2600, k: 'queue', p: 2, unit: 1791 },
  { i: 5, t: 2700, k: 'queue', p: 9, unit: 4 },
  { i: 6, t: 3000, k: 'build', p: 1, building: 70, x: 10, y: 12.5 },
  { i: 7, t: 3100, k: 'build', p: 1, building: 70, x: 10, y: 12.5 },
  { i: 8, t: 3200, k: 'wall', p: 1, building: 72, x: 1 },
  { i: 9, t: 4000, k: 'research', p: 1, tech: 101 },
  { i: 10, t: 9000, k: 'research', p: 1, tech: 101 },
  { i: 11, t: 15000, k: 'research', p: 1, tech: 101 },
  { i: 12, t: 16000, k: 'research', p: 1, tech: 22 },
  { i: 13, t: 17000, k: 'research', p: 2, tech: 906 },
  { i: 14, t: 18000, k: 'research', p: 3, tech: 907 },
  { i: 15, t: 18500, k: 'research', p: 3, tech: 908 },
  { i: 16, t: 19000, k: 'buy', p: 1, resource: 0, amount: 100 },
  { i: 17, t: 19100, k: 'buy', p: 1, resource: 0, amount: 100 },
  { i: 18, t: 19200, k: 'sell', p: 1, resource: 3, amount: 50 },
  { i: 19, t: 19300, k: 'sell', p: 1, resource: 7 },
  { i: 20, t: 19400, k: 'tribute', p: 1, to: 3, gold: 100 },
  { i: 21, t: 20000, k: 'state', players: [{ p: 1, resources: 400, objects: 12 }, { p: 2, resources: 300.5 }, { p: 8 }, 4] },
  { i: 22, t: 30000, k: 'state', players: [{ p: 1, resources: 410, objects: 13 }] },
  { i: 23, t: 31000, k: 'chat', text: '--Villager Created--' },
  { i: 24, t: 32000, k: 'chat', text: '  <AI>--Villager Created--  ' },
  { i: 25, t: 33000, k: 'chat', text: '--House Built--' },
  { i: 26, t: 34000, k: 'chat', text: '--Loom Research Complete--' },
  { i: 27, t: 35000, k: 'chat', text: '--Your units are being attacked by Player 2!--' },
  { i: 28, t: 50000, k: 'chat', text: '--Your units are being attacked by Player 2!--' },
  { i: 29, t: 90000, k: 'chat', text: '--Has sido atacado por el jugador 3--' },
  { i: 30, t: 91000, k: 'chat', text: '--Something else--' },
  { i: 31, t: 92000, k: 'chat', text: '--Something else--' },
  { i: 32, t: 93000, k: 'chat', text: '--Aldeanos creados--' },
  { i: 33, t: 94000, k: 'chat', text: '--Investigación completada--' },
  { i: 34, t: 95000, k: 'chat', text: '<player_id,2,0> advanced to the Feudal Age' },
  { i: 35, t: 96000, k: 'chat', text: '<player_id,1,0>  ha alcanzado la Edad de los Castillos' },
  { i: 36, t: 97000, k: 'chat', text: '@#1<player_id,2,0>: gl hf <player_id,9,0>' },
  { i: 37, t: 98000, k: 'chat', text: 'line\nbreak <player_id,3,1> imperial' },
  { i: 38, t: 99000, k: 'chat' },
  { i: 39, t: 100000, k: 'resign', p: 3 },
  { i: 40, t: 99500, k: 'mystery', p: 2 },
  { i: 41, t: 101000, k: 'chat', text: '--x--', p: 1 },
]
const names = [
  { kind: 'tech', id: 906, name: 'Taught Tech', at: '2026-12-10T00:00:00+00:00' },
  { kind: 'civ', id: 99, name: 'Taught Civ', at: '2026-12-10T00:00:01+00:00' },
  { kind: 'map', id: 77, name: 'Taught Map', at: '2026-12-10T00:00:02+00:00' },
]
const NODE_COLUMNS = ['id', 'public_key', 'state', 'hostname', 'os', 'arch', 'agent_version', 'mac', 'lan_ip', 'first_seen_at', 'last_seen_at', 'approved_at', 'approved_by', 'revoked_at', 'policy', 'policy_changed_by', 'policy_changed_at', 'device']
const nodeRow = (id: string, hostname: string, policy: unknown) => ({
  id, public_key: '01'.repeat(32), state: 'approved', hostname, os: 'windows', arch: 'x86_64', agent_version: '0.40.1',
  mac: null, lan_ip: null, first_seen_at: '2026-10-01T08:00:00+00:00', last_seen_at: '2026-12-16T22:10:05+00:00',
  approved_at: null, approved_by: null, revoked_at: null, policy, policy_changed_by: null, policy_changed_at: null, device: null,
})
const nodeRows = [nodeRow(A, 'Gaming-PC', { displayName: 'Zed PC' }), nodeRow(B, 'Laptop', null)]
const nodeImage = (r: any) => `{${NODE_COLUMNS.map((c) => `"${c}": ${jsonb(r[c])}`).join(', ')}}`

const images = {
  aoe_clients: clients.map(image),
  aoe_games: games.map(image),
  aoe_ops: [
    ...g0ops.map((b) => image({ key: 'g0', first: b.first, count: b.ops.length, ops: b.ops })),
    image({ key: 'g1', first: 0, count: g1ops.length, ops: g1ops }),
  ],
  aoe_names: names.map(image),
  nodes: nodeRows.map(nodeImage),
}
// As drizzle hands them over: parsed from the jsonb text, dates as Dates.
const back = (t: string) => JSON.parse(t)
const date = (v: string | null) => (v === null ? null : new Date(v))
g.__tables = {
  clients: images.aoe_clients.map(back).map((r) => ({ nodeId: r.node_id, at: new Date(r.at), body: r.body })),
  games: images.aoe_games.map(back).map((r) => ({
    key: r.key, nodeId: r.node_id, startedAt: date(r.started_at), endedAt: date(r.ended_at), updatedAt: date(r.updated_at),
    lobby: r.lobby, status: r.status, summary: r.summary, ops: r.ops,
  })),
  ops: images.aoe_ops.map(back),
  names: images.aoe_names.map(back).map((r) => ({ ...r, at: new Date(r.at) })),
}
g.__nodeRows = images.nodes.map(back)

// ── the bus ──
const { ingest } = await import('/w/app/src/core/aoe/ingest.ts')
const { takePart } = await import('/w/app/src/core/league/screen.ts')
const { fetchAoeLiveFn, fetchAoeGamesFn, fetchAoeGameFn } = await import('/w/app/src/server/aoe.ts')
const aoe = (id: string, kind: string, key: string, body: unknown) =>
  serde({ e: 'nodes.aoe', p: { id, frame: { kind, key, at: '2026-12-17T10:00:00.250Z', body } } })
const g1 = games[1]
const lines = [
  aoe(A, 'client', '', { found: true, dirs: ['C:/Games/AoE'], looked: ['C:/Games/AoE', 'D:/'], recordings: 3, playing: { key: 'g1', file: 'rec.aoe2record' }, dropped: 0 }),
  aoe(C, 'game', 'g1', g1.lobby),
  aoe(C, 'ops', 'g1', { first: 0, ops: g1ops }),
  aoe(C, 'status', 'g1', { live: true, ended: false, clock: 101000, ops: g1ops.length, bytes: 4096, holding: true, lost: null }),
  aoe(C, 'client', '', 7),
  serde({ e: 'nodes.screen', p: { id: A, part: { id: 1, part: 0, parts: 1, at: '2026-12-17T10:01:00Z', width: 1280, height: 720, window: 'aoe', data: 'QQ' } } }),
]
for (const line of lines) {
  const { e, p } = JSON.parse(line)
  if (e === 'nodes.aoe') ingest(p.id, p.frame)
  if (e === 'nodes.screen') takePart(p.id, p.part)
}
await g[Symbol.for('daedalus.aoe')].chain

type Fn = { v: (x: unknown) => unknown; h: (a: unknown) => Promise<unknown> }
const run = async (fn: Fn, input: unknown) => {
  try {
    return reply(await fn.h({ data: fn.v(input), context: {} }))
  } catch {
    return null
  }
}
const cases: Record<string, unknown>[] = []
cases.push({ op: 'aoe.now', name: 'live', input: null, reply: await run(fetchAoeLiveFn as never, null) })
cases.push({ op: 'aoe.history', name: 'all', input: null, reply: await run(fetchAoeGamesFn as never, null) })
const matchCases: Record<string, unknown> = {
  heard: { key: 'g1' },
  copied: { key: 'g0' },
  missing: { key: 'nope' },
  keyNumber: { key: 5 },
  noKey: {},
}
for (const [name, input] of Object.entries(matchCases)) {
  cases.push({ op: 'aoe.match', name, input, reply: await run(fetchAoeGameFn as never, input) })
}
process.stdout.write(`${JSON.stringify({ requestId, datasets, tables, images, lines, connected: [A, B], cases }, null, 1)}\n`)
TS
echo "wrote $here/aoe.json"
