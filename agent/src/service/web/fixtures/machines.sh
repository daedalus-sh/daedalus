#!/usr/bin/env bash
# Writes machines.json: what Node answers for the machines and games
# operations the controller serves beside it (machines.rs), computed by the
# real TypeScript in a throwaway node:24 with no network:
#
#   claude.action, providers.provider_action  the controller's `actions.get`
#       answer through the app's wire decoder (host/controller/wire.ts) and
#       the server functions' own shaping;
#   nodes.session_host  `readSessionHost` (host/session-host.ts) over
#       `santree.status` answers and errors;
#   league.history  `readGames` (core/league/read.ts) over made-up rows of
#       league_games and league_latest. The rows are written here once as
#       PostgreSQL's `to_jsonb` text (the images the history mirror keeps);
#       the database's part, `listGames`, is played from those images the
#       way the query reads them, and the Rust test seeds a store with the
#       same images.
#
# Every value is made up: no game, machine or session of the box goes in
# here. Run after `app/node_modules` is installed (or name another with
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
  -e TZ=UTC docker.io/library/node:24 \
  bash -ec 'cat >/tmp/machines.mts; node_modules/.bin/tsx /tmp/machines.mts' >"$here/machines.json" <<'TS'
import { registerHooks } from 'node:module'
const g = globalThis as Record<string, unknown>
const mocks: Record<string, string> = {
  '../../lib/repo/league':
    'export const listGames=async(l)=>globalThis.__games(l); export const sizes=async()=>globalThis.__sizes',
  './ingest':
    'export const FRAME_GAMES=3, GAMES_KEPT=200; export const latest=async()=>globalThis.__latest',
}
registerHooks({
  resolve(id, ctx, next) {
    if (id in mocks && ctx.parentURL?.endsWith('/core/league/read.ts')) {
      return { url: `data:text/javascript,${encodeURIComponent(mocks[id])}`, shortCircuit: true }
    }
    return next(id, ctx)
  },
})
const { ANSWERS, ControllerError } = await import('/w/app/src/host/controller/wire.ts')
const { readSessionHost } = await import('/w/app/src/host/session-host.ts')
const { readGames } = await import('/w/app/src/core/league/read.ts')
console.error = () => {}
const requestId = '0b6f7c1e-5a2d-4c39-8e1f-2d7a9b3c4e51'
// dispatch.ts invoke: Response.json({ version: 1, requestId, value: value ?? null })
const reply = (value: unknown) => JSON.stringify({ version: 1, requestId, value: value ?? null })

// A controller whose one answer is `raw` (the line's `ok`, as Rust wrote
// it), or an error line's code and message.
type Answer = { ok: string } | { err: [string, string] }
const controller = (answer: Answer) => ({
  call: async (m: keyof typeof ANSWERS) => {
    if ('err' in answer) throw new ControllerError(answer.err[0] as never, answer.err[1])
    return ANSWERS[m](JSON.parse(answer.ok), '')
  },
})

// ── actions.get, behind claude.action and providers.provider_action ──────
const actions: Record<string, Answer> = {
  none: { ok: 'null' },
  done: { ok: '{"state":"done","detail":"stopped session 4f2c"}' },
  running: { ok: '{"state":"running","detail":""}' },
  // As serde_json writes it: a control character escaped, the rest as is.
  refused: {
    ok: JSON.stringify({ state: 'refused', detail: 'no session "x" here — \u001f ✓ \u{1f600}' }),
  },
  failed: { ok: '{"state":"failed","detail":"exit status 1\\nline two"}' },
}
const cases: Record<string, { answer: Answer; reply: string }> = {}
for (const [name, answer] of Object.entries(actions)) {
  // Both functions return the call's answer as decoded.
  const value = await controller(answer).call('actions.get')
  cases[`actions/${name}`] = { answer, reply: reply(value) }
}

// ── santree.status, behind nodes.session_host ────────────────────────────
const status = (o: Record<string, unknown>) =>
  JSON.stringify({
    state: 'running',
    version: '0.4.1',
    restart_pending: false,
    live_ptys: 2,
    connections: [],
    error: null,
    ...o,
  })
const hosts: Record<string, Answer> = {
  running: {
    ok: status({
      connections: [
        { node: '0123456789abcdef', name: 'gaming-pc', count: 2 },
        { node: 'fedcba9876543210', name: null, count: 1 },
      ],
    }),
  },
  one: { ok: status({ live_ptys: 1, restart_pending: true }) },
  idle: { ok: status({ live_ptys: 0 }) },
  stale: { ok: status({ state: 'stale', live_ptys: 3, error: 'allow-list not written: busy' }) },
  stopped: { ok: status({ state: 'stopped', live_ptys: 4 }) },
  missing: { ok: status({ state: 'missing', version: null, live_ptys: 0 }) },
  unsupported: { err: ['unsupported', 'no session host on this box'] },
  unavailable: { err: ['unavailable', 'the session host did not answer'] },
}
for (const [name, answer] of Object.entries(hosts)) {
  cases[`session_host/${name}`] = {
    answer,
    reply: reply(await readSessionHost({ controller: controller(answer) } as never)),
  }
}

// ── league.history ───────────────────────────────────────────────────────
// PostgreSQL's jsonb text: keys by length, then bytes; ", " and ": ".
// A string `#n:<text>` is a number written as the database keeps it.
const jsonb = (v: unknown): string => {
  if (typeof v === 'string' && v.startsWith('#n:')) return v.slice(3)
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
const at = (i: number) => new Date(Date.UTC(2026, 10, 1) + i * 3_600_000)
// to_jsonb(timestamptz) in a session at UTC, and one at another offset.
const ts = (d: Date, micros = '481', offset = '+00:00') =>
  `${d.toISOString().slice(0, 19)}.${String(d.getUTCMilliseconds()).padStart(3, '0')}${micros}${offset}`
const minus3 = (d: Date) => {
  const local = new Date(d.getTime() - 3 * 3_600_000)
  return `${local.toISOString().slice(0, 23)}907-03:00`
}
const game = (i: number, o: Record<string, unknown> = {}) =>
  jsonb({
    game_id: 7_100_000_000 + i,
    node_id: '0123456789abcdef',
    started_at: ts(at(i)),
    ended_at: ts(at(i + 0.5)),
    updated_at: ts(at(i + 1)),
    summary: { win: i % 2 === 0, kills: i, deaths: 1, assists: 2, championId: 1 },
    champ_select: null,
    session: { phase: 'EndOfGame' },
    live: null,
    eog: i % 3 === 0 ? { ok: true } : null,
    detail: i % 4 === 0 ? { participants: [1, 2, 3] } : null,
    timeline: null,
    frames: i % 5,
    ...o,
  })
const games = [
  ...Array.from({ length: 52 }, (_, i) => game(i)),
  // Named already: kept as written, the id filled from the name.
  game(60, { summary: { win: true, champion: 'Warwick', championId: null, kda: '#n:2.50' } }),
  // No champion and an unknown id.
  game(61, { summary: { championId: 999, champion: null } }),
  // No champion key at all, a known id: the name is added after the rest.
  game(62, { summary: { queue: 'ARAM', championId: 2 } }),
  // Neither key.
  game(63, { summary: {} }),
  // No start: ordered by its last update; another offset; odd text.
  game(64, {
    started_at: null,
    updated_at: minus3(at(70)),
    ended_at: minus3(at(69.75)),
    summary: { note: 'ünïcödé   "q" \\ 😀', big: '#n:1e21', small: '#n:0.000001', neg: '#n:-0' },
  }),
  // A name that the lowest id carries, and a mode's copy of it.
  game(65, { summary: { champion: 'Annie', championId: null, rank: '#n:12.0' } }),
]
const owned = (o: Record<string, unknown>) =>
  jsonb({
    node_id: '0123456789abcdef',
    kind: 'lcu',
    key: '/lol-champions/v1/owned-champions-minimal',
    seq: 41,
    at: ts(at(80)),
    body: [
      { id: 1, name: 'Annie', alias: 'Annie' },
      { id: 2, name: 'Olaf' },
      { id: 60019, name: 'Warwick' },
      { id: 19, name: 'Warwick' },
      { id: 'x', name: 'Not an id' },
      { id: 3 },
    ],
    ...o,
  })
const latest = [
  owned({}),
  // Another node whose list adds a name; the summoner key is not a list.
  owned({ node_id: 'fedcba9876543210', body: [{ id: 4, name: 'Twisted Fate' }] }),
  jsonb({
    node_id: '0123456789abcdef',
    kind: 'lcu',
    key: '/lol-summoner/v1/current-summoner',
    seq: 2,
    at: ts(at(80)),
    body: { puuid: 'p-1' },
  }),
]
// listGames: the columns the query selects, newest first by
// coalesce(started_at, updated_at), as postgres-js hands them over.
g.__games = (limit: number) =>
  games
    .map((t) => JSON.parse(t))
    .sort(
      (a, b) =>
        Date.parse(b.started_at ?? b.updated_at) - Date.parse(a.started_at ?? a.updated_at),
    )
    .slice(0, limit)
    .map((r) => ({
      gameId: r.game_id,
      nodeId: r.node_id,
      startedAt: r.started_at === null ? null : new Date(r.started_at),
      endedAt: r.ended_at === null ? null : new Date(r.ended_at),
      summary: r.summary,
      frames: r.frames,
      hasDetail: r.detail !== null,
      hasTimeline: r.timeline !== null,
      hasEog: r.eog !== null,
    }))
// The database's own figures: the Rust answer gives the store's, and the
// comparison takes this field from each side as its own (machines.rs).
g.__sizes = [
  { table: 'league_games', bytes: 1_646_592, rows: 58 },
  { table: 'league_frames', bytes: 8_192, rows: 0 },
  { table: 'league_latest', bytes: 49_152, rows: 3 },
]
const nodes = new Map<string, Map<string, unknown>>()
for (const t of latest) {
  const r = JSON.parse(t)
  if (!nodes.has(r.node_id)) nodes.set(r.node_id, new Map())
  nodes.get(r.node_id)?.set(`${r.kind}\u0000${r.key}`, {
    kind: r.kind,
    key: r.key,
    seq: r.seq,
    at: new Date(r.at).toISOString(),
    body: r.body,
  })
}
g.__latest = nodes
const history = { games, latest, reply: reply(await readGames()) }
process.stdout.write(`${JSON.stringify({ requestId, cases, history }, null, 1)}\n`)
TS
echo "wrote $here/machines.json"
