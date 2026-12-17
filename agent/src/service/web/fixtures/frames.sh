#!/usr/bin/env bash
# Writes frames.json: what Node answers for the reads over the machines'
# newest game frames the controller serves beside it (frames.rs), computed by
# the real TypeScript in a throwaway node:24 with no network:
#
#   league.league_key  `readKey` (core/league/read.ts) over `ingest`'s memory
#       (core/league/ingest.ts), filled first from league_latest;
#   league.screen      `fetchLeagueScreenFn` (server/league.ts) over
#       `takePart`'s pictures (core/league/screen.ts).
#
# The bus lines are written here as the controller's serde_json writes them
# (keys sorted); Node is handed each line's payload as its client parses it,
# and the Rust test feeds the same lines to its own reader. league_latest is
# written once as PostgreSQL's `to_jsonb` text (the images the copy keeps).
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
  bash -ec 'cat >/tmp/frames.mts; node_modules/.bin/tsx /tmp/frames.mts' >"$here/frames.json" <<'TS'
import { registerHooks } from 'node:module'
const g = globalThis as Record<string, any>
const data = (src: string) => ({ url: `data:text/javascript,${encodeURIComponent(src)}`, shortCircuit: true })
// The tables are the copy's: league_latest is read once, every write is dropped.
const repo = `export const readLatest=async()=>globalThis.__latestRows
export const putLatest=async()=>{}, ensureGame=async()=>({summary:{},startedAt:null}), updateGame=async()=>{}
export const nextFrame=async()=>0, insertFrames=async()=>{}, prune=async()=>({frames:0,games:0})`
const byParent: Record<string, Record<string, string>> = {
  '/core/league/ingest.ts': { './track': 'export const observe=()=>{}' },
  '/server/league.ts': {
    './fn': `const fn = { validator: (v) => ({ handler: (h) => ({ v, h }) }), handler: (h) => ({ v: (x) => x, h }) }
export const readFn = fn, adminFn = fn, publicFn = fn`,
  },
  '/lib/contract/fields.ts': { '../modules/registry': 'export const isModuleId=()=>false' },
}
registerHooks({
  resolve(id, ctx, next) {
    for (const [parent, mocks] of Object.entries(byParent)) {
      if (ctx.parentURL?.endsWith(parent) && id in mocks) return data(mocks[id])
    }
    const r = next(id, ctx)
    if (r.url.endsWith('/src/lib/repo/league.ts')) return data(repo)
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
// serde_json's text of a Value: keys sorted by bytes.
const serde = (v: unknown): string =>
  JSON.stringify(v, (_k, x) =>
    x && typeof x === 'object' && !Array.isArray(x)
      ? Object.fromEntries(Object.entries(x).sort(([a], [b]) => Buffer.compare(Buffer.from(a), Buffer.from(b))))
      : x)

const A = '0123456789abcdef', B = 'fedcba9876543210', C = '1111222233334444'
const COLUMNS = ['node_id', 'kind', 'key', 'seq', 'at', 'body']
const latest = [
  { node_id: A, kind: 'lcu', key: '/lol-summoner/v1/current-summoner', seq: 3, at: '2026-12-16T20:00:00.123456+00:00', body: { puuid: 'p-1', gameName: 'Zed', 'ü': [1, 2.5, { z: null, a: true }] } },
  { node_id: A, kind: 'client', key: '', seq: 4, at: '2026-12-16T20:00:01+00:00', body: { running: false } },
  { node_id: B, kind: 'live', key: '/liveclientdata/allgamedata', seq: 9, at: '2026-12-16T21:30:00.5+00:00', body: null },
]
const images = latest.map((r) => `{${COLUMNS.map((c) => `"${c}": ${jsonb((r as any)[c])}`).join(', ')}}`)
// As drizzle hands them over: from the jsonb text, so the bodies keep its key order.
g.__latestRows = images.map((t) => JSON.parse(t)).map((r) => ({ nodeId: r.node_id, kind: r.kind, key: r.key, seq: r.seq, at: new Date(r.at), body: r.body }))

const { ingest } = await import('/w/app/src/core/league/ingest.ts')
const { takePart } = await import('/w/app/src/core/league/screen.ts')
const { readKey } = await import('/w/app/src/core/league/read.ts')
const { fetchLeagueScreenFn, fetchLeagueKeyFn } = await import('/w/app/src/server/league.ts')

const league = (id: string, seq: number, kind: string, key: string, body: unknown) =>
  serde({ e: 'nodes.league', p: { id, frame: { seq, at: `2026-12-17T10:00:${String(seq).padStart(2, '0')}.250Z`, kind, key, body } } })
const part = (id: string, pid: number, n: number, parts: number, window: string, d: string) =>
  serde({ e: 'nodes.screen', p: { id, part: { id: pid, part: n, parts, at: `2026-12-17T10:01:0${n}Z`, width: 1920, height: 1080, window, data: d } } })
const lines = [
  league(A, 10, 'client', '', { running: true, phase: 'InProgress' }),
  league(A, 11, 'lcu', '/lol-gameflow/v1/session', { gameData: { gameId: 7, queue: { id: 420 } }, phase: 'InProgress', note: 'quote " and é  ' }),
  league(A, 12, 'live', '/liveclientdata/allgamedata', { gameData: { gameTime: 61.5 }, n: 1e21, m: -0.0, big: 12345678901234567 }),
  league(A, 13, 'live', '/liveclientdata/allgamedata', { gameData: { gameTime: 62.75 } }),
  league(C, 1, 'lcu', '/lol-summoner/v1/current-summoner', null),
  part(A, 5, 0, 2, 'game', 'AAAA'),
  part(A, 5, 1, 2, 'game', 'BBBB/+=='),
  part(B, 1, 0, 3, 'aoe', 'x'),
  part(B, 1, 1, 3, 'aoe', 'y'),
  part(B, 1, 2, 3, 'aoe', 'z'),
  part(C, 2, 0, 2, 'game', 'p'),
  part(C, 2, 0, 2, 'game', 'q'),
  part(C, 3, 1, 2, 'game', 'r'),
  serde({ e: 'nodes.left', p: { id: C } }),
]
for (const line of lines) {
  const { e, p } = JSON.parse(line)
  if (e === 'nodes.league') ingest(p.id, p.frame)
  if (e === 'nodes.screen') takePart(p.id, p.part)
}
await g[Symbol.for('daedalus.league')].chain

type Fn = { v: (x: unknown) => unknown; h: (a: unknown) => Promise<unknown> }
const run = async (fn: Fn, input: unknown) => {
  try {
    return reply(await fn.h({ data: fn.v(input), context: {} }))
  } catch {
    return null
  }
}
const cases: Record<string, unknown>[] = []
const keyCases: Record<string, unknown> = {
  memory: { node: A, kind: 'live', key: '/liveclientdata/allgamedata' },
  memoryOverCopy: { node: A, kind: 'client', key: '' },
  copied: { node: A, kind: 'lcu', key: '/lol-summoner/v1/current-summoner' },
  copiedNull: { node: B, kind: 'live', key: '/liveclientdata/allgamedata' },
  heardNull: { node: C, kind: 'lcu', key: '/lol-summoner/v1/current-summoner' },
  quoted: { node: A, kind: 'lcu', key: '/lol-gameflow/v1/session', extra: 1 },
  missing: { node: A, kind: 'lcu', key: '/nothing' },
  unknownMachine: { node: 'abcdefabcdefabcd', kind: 'client', key: '' },
  badKind: { node: A, kind: 'other', key: '' },
  badNode: { node: 'A', kind: 'client', key: '' },
  keyNotText: { node: A, kind: 'client', key: 1 },
}
for (const [name, input] of Object.entries(keyCases)) {
  cases.push({ op: 'league.league_key', name, input, reply: await run(fetchLeagueKeyFn as never, input) })
}
void readKey
const screenCases: Record<string, unknown> = {
  game: { node: A, since: null, game: 'game' },
  sameAsSince: { node: A, since: '2026-12-17T10:01:01Z', game: 'game' },
  olderSince: { node: A, since: '2026-12-17T10:00:00Z', game: 'game' },
  otherGame: { node: A, since: null, game: 'aoe' },
  aoe: { node: B, since: null, game: 'aoe' },
  outOfOrder: { node: C, since: null, game: 'game' },
  none: { node: 'abcdefabcdefabcd', since: null, game: 'game' },
  badGame: { node: A, since: null, game: 'lol' },
  sinceMissing: { node: A, game: 'game' },
  sinceNumber: { node: A, since: 1, game: 'game' },
}
for (const [name, input] of Object.entries(screenCases)) {
  cases.push({ op: 'league.screen', name, input, reply: await run(fetchLeagueScreenFn as never, input) })
}
process.stdout.write(`${JSON.stringify({ requestId, images, lines, connected: [A, B], cases }, null, 1)}\n`)
TS
echo "wrote $here/frames.json"
