#!/usr/bin/env bash
# Writes frames.json: what Node answers for the reads over the machines'
# newest game frames the controller serves beside it (frames.rs), computed by
# the real TypeScript in a throwaway node:24 with no network:
#
#   league.league_key  `readKey` (core/league/read.ts) over `ingest`'s memory
#       (core/league/ingest.ts), filled first from league_latest;
#   league.now         `readLive` (core/league/read.ts) over the same memory,
#       the machines' names from the nodes copy and Data Dragon's prices as
#       the feed reader hands them over;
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
export const nextFrame=async()=>0, insertFrames=async()=>{}, prune=async()=>({frames:0,games:0})
export const getGame=async(id)=>globalThis.__games.find((r)=>r.gameId===id)
export const framesOf=async(id,kind,key)=>globalThis.__frames.filter((f)=>f.gameId===id&&(kind===undefined||f.kind===kind)&&(key===undefined||f.key===key)).sort((a,b)=>a.n-b.n)
export const frameKeys=async(id)=>{const m=new Map();for(const f of globalThis.__frames.filter((f)=>f.gameId===id)){const k=f.kind+"\\u0000"+f.key;const e=m.get(k)??{kind:f.kind,key:f.key,count:0,bytes:null};e.count++;if(f.bodyBytes!==null)e.bytes=(e.bytes??0)+f.bodyBytes;m.set(k,e)}return [...m.values()].reverse()}`
const byParent: Record<string, Record<string, string>> = {
  '/core/league/ingest.ts': { './track': 'export const observe=()=>{}' },
  '/server/league.ts': {
    './fn': `const fn = { validator: (v) => ({ handler: (h) => ({ v, h }) }), handler: (h) => ({ v: (x) => x, h }) }
export const readFn = fn, adminFn = fn, publicFn = fn`,
  },
  '/lib/contract/fields.ts': { '../modules/registry': 'export const isModuleId=()=>false' },
  '/core/league/read.ts': {
    './catalogue': `export const worthOf=async()=>{const t=new Map(globalThis.__totals);return (id)=>t.get(id)}`,
    '../../lib/repo/nodes': 'export const allNodeRows=async()=>globalThis.__nodeRows',
  },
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
// The machines' rows, as the nodes copy keeps them and allNodeRows reads them.
const NODE_COLUMNS = ['id', 'public_key', 'state', 'hostname', 'os', 'arch', 'agent_version', 'mac', 'lan_ip', 'first_seen_at', 'last_seen_at', 'approved_at', 'approved_by', 'revoked_at', 'policy', 'policy_changed_by', 'policy_changed_at', 'device']
const nodeRow = (id: string, hostname: string, policy: unknown) => ({
  id, public_key: '01'.repeat(32), state: 'approved', hostname, os: 'windows', arch: 'x86_64', agent_version: '0.40.1',
  mac: null, lan_ip: null, first_seen_at: '2026-10-01T08:00:00+00:00', last_seen_at: '2026-12-16T22:10:05+00:00',
  approved_at: null, approved_by: null, revoked_at: null, policy, policy_changed_by: null, policy_changed_at: null, device: null,
})
const nodeRows = [nodeRow(A, 'Gaming-PC', { displayName: '  Gaming PC ' }), nodeRow(B, 'Laptop', { displayName: '   ' })]
const nodes = nodeRows.map((r) => `{${NODE_COLUMNS.map((c) => `"${c}": ${jsonb((r as any)[c])}`).join(', ')}}`)
g.__nodeRows = nodes.map((t) => JSON.parse(t))
const totals = [[3020, 1100], [1001, 300.5]]
g.__totals = totals
const vendor = JSON.stringify({ version: '16.24.1', totals })
const images = latest.map((r) => `{${COLUMNS.map((c) => `"${c}": ${jsonb((r as any)[c])}`).join(', ')}}`)
// As drizzle hands them over: from the jsonb text, so the bodies keep its key order.
g.__latestRows = images.map((t) => JSON.parse(t)).map((r) => ({ nodeId: r.node_id, kind: r.kind, key: r.key, seq: r.seq, at: new Date(r.at), body: r.body }))

const { ingest } = await import('/w/app/src/core/league/ingest.ts')
const { takePart } = await import('/w/app/src/core/league/screen.ts')
const { readKey } = await import('/w/app/src/core/league/read.ts')
const { fetchLeagueScreenFn, fetchLeagueKeyFn, fetchLeagueLiveFn } = await import('/w/app/src/server/league.ts')

const league = (id: string, seq: number, kind: string, key: string, body: unknown) =>
  serde({ e: 'nodes.league', p: { id, frame: { seq, at: `2026-12-17T10:00:${String(seq).padStart(2, '0')}.250Z`, kind, key, body } } })
const part = (id: string, pid: number, n: number, parts: number, window: string, d: string) =>
  serde({ e: 'nodes.screen', p: { id, part: { id: pid, part: n, parts, at: `2026-12-17T10:01:0${n}Z`, width: 1920, height: 1080, window, data: d } } })
const lines = [
  league(A, 10, 'client', '', { running: true, phase: 'InProgress' }),
  league(A, 11, 'lcu', '/lol-gameflow/v1/session', { gameData: { gameId: 7, queue: { id: 420 } }, phase: 'InProgress', note: 'quote " and é  ' }),
  league(A, 12, 'live', '/liveclientdata/allgamedata', { gameData: { gameTime: 61.5 }, n: 1e21, m: -0.0, big: 12345678901234567 }),
  league(A, 13, 'live', '/liveclientdata/allgamedata', {
    activePlayer: { riotId: 'Me#EUW', currentGold: 512.25, level: 7, championStats: { attackDamage: 70.5, '2': 'two', b: null } },
    allPlayers: [
      { riotId: 'Me#EUW', championName: 'Ahri', team: 'ORDER', position: 'MIDDLE', level: 7, scores: { kills: 2, deaths: 1, assists: 3, creepScore: 51, wardScore: 4.5 },
        items: [{ itemID: 3020, displayName: 'Sorcerer\'s Shoes', count: 1, price: 350, slot: 0 }, { itemID: 2003, displayName: 'Potion', count: 2, price: 50, slot: 1 }, { itemID: 1001, count: 1 }],
        summonerSpells: { summonerSpellOne: { displayName: 'Flash' }, summonerSpellTwo: { displayName: '' } }, runes: { keystone: { displayName: 'Electrocute' } }, isDead: false, respawnTimer: 0 },
      { summonerName: 'Bot Annie', championName: 'Annie', team: 'CHAOS', isBot: true, isDead: true, respawnTimer: 12.5, scores: { kills: 1 } },
      { riotId: '', team: '1', scores: {} },
    ],
    events: { Events: [{ EventID: 0, EventName: 'GameStart', EventTime: 0.05 }, { EventID: 1, EventName: 'ChampionKill', EventTime: 50.25, KillerName: 'Me', '7': 1, Assisters: ['x'] }, 3] },
    gameData: { gameTime: 62.75, gameMode: 'CLASSIC', mapName: '' },
  }),
  league(A, 14, 'lcu', '/lol-champions/v1/owned-champions-minimal', [{ id: 103, name: 'Ahri' }, { id: 1, name: 'Annie' }, { id: 'x', name: 'Bad' }, { id: 1.5, name: 'Half' }, { id: 103, name: 'Ahri again' }]),
  league(A, 15, 'lcu', '/lol-champ-select/v1/session', { gameId: 7, myTeam: [] }),
  league(A, 16, 'lcu', '/lol-match-history/v1/products/lol/current-summoner/matches?begIndex=0&endIndex=19', { games: {} }),
  league(A, 17, 'lcu', '/lol-ranked/v1/current-ranked-stats', null),
  league(A, 18, 'client', '', { running: true, phase: 'InProgress', tls: 'ok', errors: ['e1'], dropped: 2 }),
  league(C, 2, 'client', '', { running: false, errors: null, install: 'C:/Riot' }),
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
cases.push({ op: 'league.now', name: 'all', input: null, reply: await run(fetchLeagueLiveFn as never, null) })

// ── league.match: `readGame` over league_games and league_frames ──
const { diff } = await import('/w/app/src/lib/league/diff.ts')
const LIVE_KEY = '/liveclientdata/allgamedata'
const player = (riotId: string, champ: string, team: string, kills: number, items: unknown[]) => ({
  riotId, championName: champ, team, level: 6, scores: { kills, deaths: 1, assists: 2, creepScore: 40 + kills },
  items, summonerSpells: {},
})
const live = (t: number, extra: number) => ({
  activePlayer: { riotId: 'Zed#EUW', currentGold: 500 + t, level: 7 },
  allPlayers: [
    player('Zed#EUW', 'Ahri', 'ORDER', 1 + extra, [{ itemID: 3020, displayName: 'Boots', count: 1, price: 300, slot: 0 }]),
    player('Foe#1', 'Zed', 'CHAOS', 2, [{ itemID: 1001, count: 2, price: 1, slot: 1 }]),
    player('Mid#2', 'Lux', '100', 0, []),
  ],
  events: { Events: [{ EventID: 0, EventName: 'GameStart', EventTime: 0.1 }] },
  gameData: { gameTime: t, gameMode: 'CLASSIC', mapName: 'Map11' },
})
const b0 = live(60.5, 0), b1 = live(75, 1), b2 = { ...live(90, 1), gameData: { gameTime: 90 } }
const b3 = live(120, 2)
const frameRows = [
  { n: 0, kind: 'live', key: LIVE_KEY, full: true, body: b0 },
  { n: 1, kind: 'live', key: LIVE_KEY, full: false, body: diff(b0, b1) },
  { n: 2, kind: 'live', key: LIVE_KEY, full: false, body: diff(b1, b2) },
  // Paths that reach nothing, an index past the end, a key into an array.
  { n: 3, kind: 'live', key: LIVE_KEY, full: false, body: { set: [[['nope', 'x'], 1], [['allPlayers', 9], 1], [['allPlayers', '0'], 1], [['allPlayers', 0, 'level'], 11]], del: [['gameData', 'gameMode'], ['allPlayers', 1]] } },
  { n: 4, kind: 'live', key: LIVE_KEY, full: true, body: null },
  { n: 5, kind: 'live', key: LIVE_KEY, full: false, body: { set: [[['a'], 1]], del: [] } },
  { n: 6, kind: 'live', key: LIVE_KEY, full: false, body: { set: [[[], b3]], del: [] } },
  { n: 7, kind: 'lcu', key: '/lol-gameflow/v1/session', full: true, body: { phase: 'InProgress' } },
  { n: 8, kind: 'lcu', key: '/lol-gameflow/v1/session', full: false, body: { set: [[['phase'], 'EndOfGame']], del: [] } },
  { n: 9, kind: 'client', key: '', full: true, body: null },
  { n: 10, kind: 'live', key: LIVE_KEY, full: false, body: diff(b3, { ...b3, gameData: { ...b3.gameData, gameTime: 130 } }) },
]
const detail = {
  gameVersion: '16.23.843.1362',
  teams: [{ teamId: 100, win: 'Fail', towerKills: 3, dragonKills: 1 }, { teamId: 200, win: 'Win', baronKills: 1 }, { teamId: 100, win: 'Win', towerKills: 4 }],
  participantIdentities: [
    { participantId: 1, player: { gameName: 'Zed', tagLine: 'EUW', puuid: 'p-1' } },
    { participantId: 2, player: { summonerName: 'Old Name', puuid: 'p-2' } },
    { participantId: 2, player: { gameName: 'Foe', puuid: 'p-2' } },
  ],
  participants: [
    { participantId: 2, teamId: 100, championId: 238, stats: { kills: 4, deaths: 2, goldEarned: 9000.5, item0: 3020, item6: 3340, champLevel: 14, win: true } },
    { participantId: 1, teamId: 200, championId: 103, stats: { kills: 7, assists: 3, totalMinionsKilled: 150, neutralMinionsKilled: 12, totalDamageDealtToChampions: 20000, visionScore: 30 } },
    { participantId: 3, championId: 99, stats: { win: false, kills: 1 } },
  ],
}
const gameRows = [
  { game_id: 101, node_id: A, started_at: '2026-12-16T20:05:00.25+00:00', ended_at: null, updated_at: '2026-12-16T20:40:00+00:00',
    summary: { champion: 'Ahri', championId: 103, result: 'win', '10': 'x' }, champ_select: { timer: { phase: 'FINALIZATION' }, myTeam: [] },
    session: null, live: b3, eog: { gameLength: 1800 }, detail, timeline: { frames: [{ timestamp: 0 }] }, frames: 11 },
  { game_id: 102, node_id: C, started_at: null, ended_at: '2026-12-15T10:00:00+00:00', updated_at: '2026-12-15T10:00:01+00:00',
    summary: {}, champ_select: null, session: { gameData: {} }, live: null, eog: null, detail: { participants: [] }, timeline: null, frames: 0 },
  { game_id: 103, node_id: null, started_at: null, ended_at: null, updated_at: '2026-12-14T10:00:00+00:00',
    summary: { champion: null }, champ_select: null, session: null, live: { gameData: {} }, eog: null,
    detail: { participants: [{ teamId: 300, stats: { win: true, kills: 2, goldEarned: 10 } }, {}], gameVersion: 'v16' }, timeline: null, frames: 0 },
]
const GAME_COLUMNS = ['game_id', 'node_id', 'started_at', 'ended_at', 'updated_at', 'summary', 'champ_select', 'session', 'live', 'eog', 'detail', 'timeline', 'frames']
// As history.league_frames gives them: each body's stored size
// (`pg_column_size`, made up here: never its text's length) beside the row.
const FRAME_COLUMNS = ['body_bytes', 'game_id', 'n', 'at', 'kind', 'key', 'game_time', 'full', 'body']
const gameImages = gameRows.map((r) => `{${GAME_COLUMNS.map((c) => `"${c}": ${jsonb((r as any)[c])}`).join(', ')}}`)
// Out of `n` order, as the copy holds them in no order.
const frameImages = [...frameRows].reverse().map((f) =>
  `{${FRAME_COLUMNS.map((c) => `"${c}": ${jsonb(({ game_id: 101, at: '2026-12-16T20:06:00+00:00', game_time: null, body_bytes: f.body === null ? null : 3 * JSON.stringify(f.body).length + 4, ...f } as any)[c])}`).join(', ')}}`)
const games = gameImages.map((t) => JSON.parse(t)).map((r) => ({
  gameId: r.game_id, nodeId: r.node_id, startedAt: r.started_at === null ? null : new Date(r.started_at),
  endedAt: r.ended_at === null ? null : new Date(r.ended_at), updatedAt: new Date(r.updated_at), summary: r.summary,
  champSelect: r.champ_select, session: r.session, live: r.live, eog: r.eog, detail: r.detail, timeline: r.timeline, frames: r.frames,
}))
const frames = frameImages.map((t) => JSON.parse(t)).map((r) => ({ gameId: r.game_id, n: r.n, kind: r.kind, key: r.key, full: r.full, body: r.body, bodyBytes: r.body_bytes }))
g.__games = games
g.__frames = frames
const { fetchLeagueGameFn } = await import('/w/app/src/server/league.ts')
const matchCases: Record<string, unknown> = {
  replayed: { gameId: 101 },
  extraMember: { gameId: 101, other: true },
  noFrames: { gameId: 102 },
  noNode: { gameId: 103 },
  missing: { gameId: 999 },
  idText: { gameId: '101' },
  idFraction: { gameId: 101.5 },
  idHuge: { gameId: 2 ** 60 },
  inArray: [{ gameId: 101 }],
  noId: {},
}
for (const [name, input] of Object.entries(matchCases)) {
  cases.push({ op: 'league.match', name, input, reply: await run(fetchLeagueGameFn as never, input) })
}
process.stdout.write(`${JSON.stringify({ requestId, images, nodes, gameImages, frameImages, vendor, lines, connected: [A, B], cases }, null, 1)}\n`)
TS
echo "wrote $here/frames.json"
