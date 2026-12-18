#!/usr/bin/env bash
# Writes league.json: what the app's League MCP tools answer
# (app/src/core/league/assist.ts), computed by the real TypeScript in a
# throwaway node:24 with no network. mcp/league.rs's tests run the
# controller's port over the same inputs and match every text byte for byte.
#
# assist.ts reads the machines' newest frames (ingest.ts `latest`), the kept
# games (read.ts `readGames`, `readGame`), the pictures (screen.ts), the
# item catalogue (catalogue.ts) and the game's log (track.ts). Those modules
# are swapped here for stubs over made-up values (a module loader hook), so
# what runs is assist.ts and lib/league/ as they ship. The values are the
# operations' own shapes: `games` is the `league.history` operation's list,
# `details` what `league.match` answers.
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
  bash -ec 'cat >/tmp/league.mts; node_modules/.bin/tsx /tmp/league.mts' >"$here/league.json" <<'TS'
import { register } from 'node:module'

// ── the stubs: what assist.ts reads, from globalThis.__league ──
const STUBS: Record<string, string> = {
  '/core/league/ingest.ts': `
    export const latest = async () => new Map(globalThis.__league.latest.map(([id, frames]) =>
      [id, new Map(frames.map((f) => [f.kind + '\\u0000' + f.key, f]))]))`,
  '/core/league/read.ts': `
    export const readGames = async (n) => ({ games: globalThis.__league.games.slice(0, n), storage: [] })
    export const readGame = async (id) => globalThis.__league.details[String(id)] ?? null`,
  '/core/league/screen.ts': `
    export const screenMeta = (id) => globalThis.__league.screens[id] ?? null
    export const screenSince = (id) => globalThis.__league.screens[id] ?? null`,
  '/core/league/catalogue.ts': `
    export const worthOf = async () => globalThis.__league.worth
    export const catalogue = async () => null`,
  '/core/league/track.ts': `
    export const changes = () => []`,
}
const hooks = `
const STUBS = ${JSON.stringify(STUBS)}
export async function load(url, context, next) {
  for (const [end, source] of Object.entries(STUBS)) {
    if (url.startsWith('file://') && url.endsWith(end)) return { format: 'module', source, shortCircuit: true }
  }
  return next(url, context)
}`
register(`data:text/javascript,${encodeURIComponent(hooks)}`)

const G = globalThis as any
G.__league = { latest: [], games: [], details: {}, screens: {}, worth: null }
const assist = await import('/w/app/src/core/league/assist.ts')

// ── the kept games, newest first (the league.history operation's list) ──
const summary = (over: Record<string, unknown>) => ({
  champion: 'Ahri', championId: 103, mode: 'CLASSIC', queue: 'Ranked Solo/Duo', result: 'win',
  kills: 5, deaths: 3, assists: 7, cs: 180, gold: 11_000, durationSecs: 1_800, startedAt: null,
  ...over,
})
const champs: [string | null, number | null][] = [
  ['Ahri', 103], ['Lux', 99], ['Jinx', 222], [null, 64], ['Garen', null], [null, null],
]
const games: unknown[] = []
for (let i = 0; i < 27; i++) {
  const [champion, championId] = champs[(i * 7) % champs.length]!
  const s = summary({
    champion,
    championId,
    result: i % 9 === 4 ? null : i % 3 === 0 ? 'loss' : 'win',
    kills: i === 6 ? null : (i * 5) % 13,
    deaths: i % 4 === 0 ? 0 : (i * 3) % 7,
    assists: (i * 11) % 17,
    cs: i === 8 ? null : 100 + i * 9,
    gold: i === 9 ? null : 8_000 + i * 333,
    durationSecs: i === 10 ? null : i === 11 ? 0 : 1_200 + i * 61,
    queue: i % 5 === 2 ? null : i % 5 === 3 ? 'ARAM' : 'Ranked Solo/Duo',
    mode: i % 10 === 7 ? null : 'CLASSIC',
  })
  games.push({
    gameId: 7_000_000_000 + i,
    startedAt: i === 12 ? null : `2026-12-${String(18 - Math.floor(i / 3)).padStart(2, '0')}T1${String(i % 10)}:00:00.000Z`,
    endedAt: null,
    summary: s,
    frames: i % 4 === 1 ? 0 : i * 10,
    has: { detail: true, timeline: false, eog: true },
  })
}
// One where every game is a draw of nothing: no finished games at all.
const unfinished = games.map((g: any) => ({ ...g, summary: { ...g.summary, result: null } }))

// ── the machines: one whose client runs, one in a game ──
const at = '2026-12-18T10:00:00.000Z'
const frame = (kind: string, key: string, body: unknown) => ({ kind, key, seq: 1, at, body })
const CHAMPIONS = '/lol-champions/v1/owned-champions-minimal'
const roster = [
  { id: 103, name: 'Ahri', roles: ['mage', 'assassin'] },
  { id: 99, name: 'Lux', roles: ['mage', 'support'] },
  { id: 222, name: 'Jinx', roles: ['marksman'] },
  { id: 60019, name: 'Jinx', roles: ['other'] },
  { id: 'x', name: 'Bad' },
  { id: 64, name: '' },
]
const latest: Record<string, unknown> = {
  // The first machine: closed, its own names.
  closed: ['a-closed', [frame('client', '', { running: false, phase: null }), frame('lcu', CHAMPIONS, [{ id: 103, name: 'Other Ahri' }])]],
  running: ['b-running', [frame('client', '', { running: true, phase: 'Lobby' }), frame('lcu', CHAMPIONS, roster)]],
  playing: ['c-playing', [frame('client', '', { running: true, phase: 'InProgress' }), frame('live', '/liveclientdata/allgamedata', { gameData: { gameTime: 10 } }), frame('lcu', CHAMPIONS, [{ id: 99, name: 'Lux (playing)' }])]],
}

// ── one game's detail (the league.match operation's value) ──
const point = (t: number, teams: Record<string, [number, number]>, cs: number | null) => ({
  t,
  teams: Object.fromEntries(Object.entries(teams).map(([k, [kills, itemGold]]) => [k, { kills, itemGold }])),
  me: { gold: 100, level: 3, cs },
  players: [],
})
const player = (championId: number | null, me: boolean, k: number) => ({
  championId, name: 'P#1', me, level: k === 0 ? null : 10 + k, kills: k, deaths: 2, assists: 3 + k,
  cs: 150 + k, gold: 9_000 + k, damage: 20_000 + k, vision: 20 + k, items: [0, 0, 0, 0, 0, 0, 0],
})
const board = {
  teams: [
    { teamId: 100, win: true, kills: 20, gold: 60_000, towers: 9, dragons: 3, barons: 1,
      players: [player(103, true, 5), player(99, false, 1), player(222, false, 0), player(null, false, 2)] },
    { teamId: 200, win: false, kills: 12, gold: 50_000, towers: null, dragons: null, barons: null,
      players: [player(60019, false, 4), player(77, false, 3)] },
  ],
  patch: '16.24',
}
const detail = (gameId: number, over: Record<string, unknown>) => ({
  gameId,
  summary: summary({}),
  startedAt: '2026-12-17T20:00:00.000Z',
  endedAt: '2026-12-17T20:30:00.000Z',
  series: [],
  final: null,
  board,
  keys: [],
  bodies: { champSelect: null, session: null, eog: null, detail: null, timeline: null, live: null },
  ...over,
})
const long = Array.from({ length: 41 }, (_, i) =>
  point(i * 45 + 2, i % 2 === 0 ? { ORDER: [i, i * 100], CHAOS: [i * 2, i * 90] } : { CHAOS: [i, 50], ORDER: [i + 1, 75] }, i === 3 ? null : i * 7))
const details: Record<string, unknown> = {
  '1': detail(1, { series: long, final: { me: { team: 'CHAOS' } } }),
  '2': detail(2, { series: long.slice(0, 13), final: null, summary: summary({ queue: null, mode: 'ARAM', durationSecs: null, result: 'loss' }) }),
  '3': detail(3, { series: [point(30, { ORDER: [1, 2] }, 5)], board: null, summary: summary({ queue: null, mode: null }) }),
  '4': detail(4, { series: [point(30, {}, 5), point(90, { ORDER: [1, 2] }, null)], final: { me: { team: 'ORDER' } } }),
  '5': detail(5, { series: long.slice(0, 24) }),
}

// ── the cases ──
const cases: Record<string, unknown>[] = []
const run = async (tool: string, args: Record<string, unknown>, f: () => Promise<unknown>) => {
  try {
    cases.push({ tool, args, text: JSON.stringify(await f()) })
  } catch (err) {
    cases.push({ tool, args, error: err instanceof Error ? err.message : String(err) })
  }
}
for (const [set, list] of [['games', games], ['unfinished', unfinished], ['none', []]] as const) {
  G.__league.games = list
  for (const limit of [1, 3, 10, 20, 26, 50]) {
    await run('league.history', { set, limit }, () => assist.history({ limit }))
  }
}
G.__league.details = details
for (const machines of [[], ['closed'], ['closed', 'running'], ['running', 'playing'], ['playing', 'closed']] as const) {
  G.__league.latest = machines.map((m) => latest[m])
  for (const gameId of [1, 2, 3, 4, 5, 9]) {
    await run('league.match', { machines, gameId }, () => assist.match({ gameId }))
  }
}
// ── between games: league.now's status and draft ──
const NOW = Date.parse('2026-12-18T10:00:30.400Z')
Date.now = () => NOW
const lcu = (key: string, body: unknown) => frame('lcu', key, body)
const MASTERY = '/lol-champion-mastery/v1/local-player/champion-mastery'
const account = [
  lcu('/lol-summoner/v1/current-summoner', { gameName: 'Sol', tagLine: 'EUW', summonerLevel: 312 }),
  lcu('/riotclient/region-locale', { region: 'EUW', locale: 'es_ES' }),
  lcu('/system/v1/builds', { version: '16.24.731.2490' }),
  lcu('/lol-ranked/v1/current-ranked-stats', { queues: [
    { queueType: 'RANKED_SOLO_5x5', tier: 'GOLD', division: 'II', leaguePoints: 41, wins: 30, losses: 28 },
    { queueType: 'RANKED_FLEX_SR', tier: 'NONE', division: 'NA', leaguePoints: 0, wins: 0, losses: 0 },
    { queueType: 'RANKED_TFT', tier: 'MASTER', division: 'NA', leaguePoints: 120, wins: 5, losses: 2 },
    { queueType: 'RANKED_TFT_TURBO', tier: '', wins: 0, losses: 0 },
    { queueType: 'RANKED_TFT_DOUBLE_UP', wins: 1, losses: 0 },
    { queueType: 'CHERRY', tier: 'GOLD' },
    'junk',
  ] }),
  lcu('/lol-lobby/v2/lobby', { gameConfig: { queueId: 420 } }),
  lcu('/lol-matchmaking/v1/search', { timeInQueue: 31.5, estimatedQueueTime: 90 }),
  lcu(CHAMPIONS, roster),
]
const seat = (cellId: number, championId: number, intent: number, role: string) =>
  ({ cellId, championId, championPickIntent: intent, assignedPosition: role })
const champSelect = lcu('/lol-champ-select/v1/session', {
  localPlayerCellId: 2,
  myTeam: [seat(1, 99, 0, 'top'), seat(2, 0, 103, 'middle'), seat(3, 0, 0, ''), seat(4, 555, 0, 'bottom')],
  theirTeam: [seat(5, 222, 0, ''), {}],
  actions: [[{ actorCellId: 1, type: 'ban', isInProgress: false }], [{ actorCellId: 2, type: 'pick', isInProgress: true }, { actorCellId: 5, type: 'pick', isInProgress: true }], 'x'],
  timer: { phase: 'BAN_PICK', adjustedTimeLeftInPhase: 24_500 },
  bans: { myTeamBans: [64, 0, -1, 7], theirTeamBans: [] },
})
const mastery = lcu(MASTERY, [
  { championId: 99, championLevel: 7, championPoints: 120_000, lastPlayTime: NOW - 3 * 86_400_000 },
  { championId: 103, championLevel: 10, championPoints: 250_000, lastPlayTime: NOW - 36 * 3_600_000 },
  { championId: 64, championLevel: 2, championPoints: 120_000 },
  { championId: 4242, championPoints: null },
  ...Array.from({ length: 14 }, (_, i) => ({ championId: 900 + i, championLevel: 1, championPoints: 1000 - i * 10 })),
])
const client = (running: boolean, phase: unknown) => frame('client', '', { running, phase })
Object.assign(latest, {
  lobby: ['d-lobby', [client(true, 'Lobby'), ...account]],
  queue: ['e-queue', [client(true, 'Matchmaking'), ...account.slice(0, 3)]],
  check: ['f-check', [client(true, 'ReadyCheck'), lcu('/lol-lobby/v2/lobby', { gameConfig: { queueId: 3100 } })]],
  select: ['g-select', [client(true, 'ChampSelect'), champSelect, mastery, ...account]],
  empty: ['h-empty', [client(true, 'ChampSelect'), lcu('/lol-champ-select/v1/session', { myTeam: [] })]],
  odd: ['i-odd', [client(true, 'Patching')]],
  nophase: ['j-nophase', [client(true, null)]],
  shut: ['k-shut', [client(false, 'Lobby'), ...account]],
})
G.__league.screens = { 'd-lobby': { at: '2026-12-18T09:59:58.000Z', width: 2560, height: 1440, window: 'game' } }
const quietSets = [[], ['lobby'], ['queue'], ['check'], ['select'], ['empty'], ['odd'], ['nophase'], ['shut'], ['closed'], ['shut', 'select']]
for (const set of ['games', 'unfinished'] as const) {
  G.__league.games = set === 'games' ? games : unfinished
  for (const machines of quietSets) {
    G.__league.latest = machines.map((m) => (latest as any)[m])
    await run('league.now', { set, machines }, async () =>
      (await assist.now({ since: null, window: null, ask: [], picture: null })).data)
  }
}

process.stdout.write(`${JSON.stringify({ now: NOW, screens: G.__league.screens, games, unfinished, latest, details, cases }, null, 1)}\n`)
TS
echo "wrote $here/league.json"
