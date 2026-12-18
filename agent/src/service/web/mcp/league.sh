#!/usr/bin/env bash
# Writes league.json: what the app's League MCP tools answer
# (app/src/core/league/assist.ts), computed by the real TypeScript in a
# throwaway node:24 with no network. mcp/league.rs's tests run the
# controller's port over the same inputs and match every text byte for byte.
#
# assist.ts reads the machines' newest frames (ingest.ts `latest`), the kept
# games (read.ts `readGames`, `readGame`), the pictures (screen.ts), the
# item catalogue (catalogue.ts). Those modules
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
    export const catalogue = async (patch, locale = 'en_US') => globalThis.__league.cats[locale] ?? null
    export const worthOf = async (patch = null) => {
      const cat = await catalogue(patch)
      return cat === null ? undefined : (id) => cat.get(id)?.total
    }`,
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
G.__league = { latest: [], games: [], details: {}, screens: {}, worth: null, cats: {} }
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

// ── in a game: league.now's brief and shop ──
const { parseCatalogue } = await import('/w/app/src/lib/league/items.ts')
const { observe } = await import('/w/app/src/core/league/track.ts')
const item = (name: string, total: number, tags: string[], from: string[] = [], into: string[] = [], purchasable = true) =>
  ({ name, gold: { total, purchasable }, tags, from, into, maps: { '11': true } })
const itemJson = (names: Record<string, string>) => ({ data: {
  '1001': item(names.boots ?? 'Boots', 300, ['Boots'], [], ['3006', '3020']),
  '1036': item(names.sword ?? 'Long Sword', 350, ['Damage'], [], ['3133', '6692']),
  '3133': item("Caulfield's Warhammer", 1100, ['Damage', 'AbilityHaste'], ['1036', '1036'], ['6692']),
  '6692': item(names.eclipse ?? '<rarityMythic>Eclipse</rarityMythic>', 2800, ['Damage', 'ArmorPenetration'], ['3133', '1036']),
  '1052': item('Amplifying Tome', 400, ['SpellDamage'], [], ['3108']),
  '3108': item('Fiendish Codex', 900, ['SpellDamage'], ['1052'], ['3157']),
  '1029': item('Cloth Armor', 300, ['Armor'], [], ['3157', '3047']),
  '3157': item(names.zhonya ?? "Zhonya's Hourglass", 3250, ['SpellDamage', 'Armor'], ['3108', '1029']),
  '3047': item('Plated Steelcaps', 1200, ['Boots', 'Armor'], ['1001', '1029']),
  '3006': item("Berserker's Greaves", 1100, ['Boots', 'AttackSpeed'], ['1001']),
  '3020': item("Sorcerer's Shoes", 1100, ['Boots', 'SpellDamage'], ['1001']),
  '1033': item('Null-Magic Mantle', 400, ['SpellBlock'], [], ['3065']),
  '3065': item("Spirit Visage", 2900, ['SpellBlock', 'Health'], ['1033', '1028']),
  '1028': item('Ruby Crystal', 400, ['Health'], [], ['3065']),
  '2003': item('Health Potion', 50, ['Consumable']),
  '3340': item('Stealth Ward', 0, ['Trinket']),
  '9999': item('Not Sold', 100, ['Damage'], [], [], false),
} })
const cats: Record<string, any> = {
  en_US: parseCatalogue(itemJson({})),
  es_ES: parseCatalogue(itemJson({ boots: 'Botas', sword: 'Espada larga', eclipse: 'Eclipse', zhonya: 'Reloj de arena de Zhonya' })),
}
const rows = (cat: any) => [...cat.values()].map((it: any) => [it.id, it.name, it.total, it.from, it.into, it.tags])

type P = { riotId: string; champ: string; team: string; pos: string; level: number; k: number; d: number; a: number; cs: number; items: [number, number, number][]; dead?: number }
const bag = (items: [number, number, number][], names: Record<number, string>) =>
  items.map(([itemID, count, slot]) => ({ itemID, count, slot, price: 10, displayName: names[itemID] ?? `Item ${String(itemID)}` }))
const NAMES_ES: Record<number, string> = { 1001: 'Botas', 1036: 'Espada larga', 3133: "Caulfield's Warhammer", 6692: 'Eclipse', 1052: 'Amplifying Tome', 3108: 'Fiendish Codex', 1029: 'Cloth Armor', 3157: 'Reloj de arena de Zhonya', 2003: 'Health Potion', 3340: 'Stealth Ward', 1033: 'Null-Magic Mantle', 1028: 'Ruby Crystal', 3047: 'Plated Steelcaps' }
const allgame = (o: { time: number; me: string | null; players: P[]; events: unknown[]; gold: number; stats?: Record<string, unknown>; abilities?: unknown }) => ({
  activePlayer: {
    riotId: o.me, summonerName: o.me, currentGold: o.gold, level: 9,
    championStats: o.stats ?? { currentHealth: 812.4, maxHealth: 1450.5, resourceValue: 300.2, resourceMax: 900, attackDamage: 120.5, abilityPower: 0, armor: 55.5, magicResist: 40.49, attackSpeed: 0.8256, moveSpeed: 345, abilityHaste: 10 },
    abilities: o.abilities ?? { Passive: { displayName: 'P' }, Q: { abilityLevel: 4 }, W: { abilityLevel: 1 }, E: { abilityLevel: 2 }, R: { abilityLevel: 1 } },
  },
  allPlayers: o.players.map((p) => ({
    riotId: p.riotId, championName: p.champ, team: p.team, position: p.pos, level: p.level,
    scores: { kills: p.k, deaths: p.d, assists: p.a, creepScore: p.cs, wardScore: 12.6 },
    isDead: p.dead !== undefined, respawnTimer: p.dead ?? 0,
    items: bag(p.items, NAMES_ES),
    summonerSpells: { summonerSpellOne: { displayName: 'Flash' }, summonerSpellTwo: { displayName: 'Ignite' } },
    runes: { keystone: { displayName: 'Conqueror' } },
  })),
  events: { Events: o.events },
  gameData: { gameMode: 'CLASSIC', gameTime: o.time, mapName: 'Map11' },
})
const roster5 = (team: string, base: number, champs: string[], me?: string): P[] =>
  champs.map((champ, i) => ({
    riotId: i === 0 && me !== undefined ? me : `${team}${String(i)}#EUW`, champ, team,
    pos: ['MIDDLE', 'TOP', 'JUNGLE', 'BOTTOM', 'UTILITY'][i]!, level: base + i, k: i, d: 5 - i, a: 2 * i, cs: 100 + 10 * i,
    items: i === 0 ? [[1036, 1, 0], [1001, 1, 1], [3340, 1, 6]] : i === 1 ? [[3157, 1, 0], [1052, 2, 1]] : [[1029, 1, 0], [1033, 1, 1], [1028, 1, 2], [2003, 3, 3]],
  }))
const E = (EventID: number, EventName: string, EventTime: number, more: Record<string, unknown> = {}) => ({ EventID, EventName, EventTime, ...more })
const fullEvents = [
  E(0, 'GameStart', 0),
  E(1, 'FirstBlood', 200, { Recipient: 'ORDER0' }),
  E(2, 'ChampionKill', 200, { KillerName: 'ORDER0', VictimName: 'CHAOS1#EUW', Assisters: ['ORDER2', 'Turret_T2_L_03'] }),
  E(3, 'TurretKilled', 400, { TurretKilled: 'Turret_TChaos_L1_P3_xyz', KillerName: 'Minion_T100' }),
  E(4, 'TurretKilled', 450, { TurretKilled: 'Turret_TOrder_L0_P2_abc', KillerName: 'CHAOS3' }),
  E(5, 'DragonKill', 330, { KillerName: 'CHAOS2', DragonType: 'Fire', Stolen: 'False', Assisters: [] }),
  E(6, 'DragonKill', 630, { KillerName: 'CHAOS2', DragonType: 'Water', Stolen: 'True', Assisters: ['CHAOS0'] }),
  E(7, 'DragonKill', 930, { KillerName: 'CHAOS2', DragonType: 'Earth', Stolen: true }),
  E(8, 'HordeKill', 500, { KillerName: 'ORDER2' }),
  E(9, 'HordeKill', 520, { KillerName: 'ORDER2' }),
  E(10, 'Multikill', 800, { KillerName: 'ORDER0', KillStreak: 3 }),
  E(11, 'Ace', 801, { AcingTeam: 'ORDER' }),
  E(12, 'InhibKilled', 1050, { InhibKilled: 'Barracks_T2_L1', KillerName: 'ORDER1' }),
  E(13, 'InhibKilled', 1060, { InhibKilled: 'Inhib_TChaos_L2_P1_q', KillerName: 'ORDER1' }),
  E(14, 'BaronKill', 1240, { KillerName: 'ORDER3', Assisters: ['ORDER4'] }),
  E(15, 'Unknown', 1241, {}),
  E(16, 'InhibRespawned', 1242, {}),
  E(17, 'HeraldKill', 1243, { KillerName: 'CHAOS4', Stolen: 'True' }),
  E(18, 'GameEnd', 1400, { Result: 'Win' }),
]
const gameFrames = {
  // The player mid for ORDER, dead, gold to spend; a buy and level 6 between frames.
  order: [
    allgame({ time: 600, me: 'Me#EUW', gold: 900, events: fullEvents.slice(0, 3), players: [...roster5('ORDER', 5, ['Ahri', 'Garen', 'Lee Sin', 'Jinx', 'Lux'], 'Me#EUW'), ...roster5('CHAOS', 4, ['Zed', 'Darius', 'Vi', 'Caitlyn', 'Thresh'])] }),
    allgame({ time: 610, me: 'Me#EUW', gold: 300, events: fullEvents.slice(0, 3), players: [...roster5('ORDER', 6, ['Ahri', 'Garen', 'Lee Sin', 'Jinx', 'Lux'], 'Me#EUW').map((p, i) => (i === 0 ? { ...p, items: [[1036, 2, 0], [1001, 1, 1], [1052, 1, 2], [3340, 1, 6]] as [number, number, number][] } : p)), ...roster5('CHAOS', 4, ['Zed', 'Darius', 'Vi', 'Caitlyn', 'Thresh'])] }),
    allgame({ time: 1250.7, me: 'Me#EUW', gold: 1550.9, events: fullEvents.slice(0, 18), players: [...roster5('ORDER', 11, ['Ahri', 'Garen', 'Lee Sin', 'Jinx', 'Lux'], 'Me#EUW').map((p, i) => (i === 0 ? { ...p, dead: 12.2, items: [[1036, 2, 0], [1001, 1, 1], [1052, 1, 2], [3340, 1, 6]] as [number, number, number][] } : i === 3 ? { ...p, dead: 3 } : p)), ...roster5('CHAOS', 9, ['Zed', 'Darius', 'Vi', 'Caitlyn', 'Thresh']).map((p, i) => (i < 3 ? { ...p, dead: 20 } : p))] }),
  ],
  // CHAOS, no position, alone (practice tool), a second game after the clock went back.
  alone: [
    allgame({ time: 900, me: 'Solo#1', gold: 100, events: [], players: [{ riotId: 'Solo#1', champ: 'Annie', team: 'CHAOS', pos: '', level: 3, k: 0, d: 0, a: 0, cs: 0, items: [[2003, 1, 0]] }] }),
    allgame({ time: 30, me: 'Solo#1', gold: 500, events: [E(0, 'GameStart', 0)], stats: { currentHealth: null, maxHealth: 600, resourceMax: 0 }, abilities: [], players: [{ riotId: 'Solo#1', champ: 'Annie', team: 'CHAOS', pos: '', level: 1, k: 0, d: 0, a: 0, cs: 0, items: [] }] }),
  ],
  // A champion's stats the client sent wrong: the brief fails.
  broken: [allgame({ time: 60, me: 'Solo#1', gold: 0, stats: { attackSpeed: null }, events: [], players: [{ riotId: 'Solo#1', champ: 'Annie', team: 'ORDER', pos: 'MIDDLE', level: 1, k: 0, d: 0, a: 0, cs: 0, items: [] }] })],
  // The soul taken, the Elder down, three grubs, late: and the player not among the players.
  late: [
    allgame({ time: 2000, me: 'Ghost#1', gold: 0, stats: {}, events: [
      E(1, 'DragonKill', 300, { KillerName: 'ORDER2', DragonType: 'Fire' }), E(2, 'DragonKill', 600, { KillerName: 'ORDER2', DragonType: 'Air' }),
      E(3, 'DragonKill', 900, { KillerName: 'ORDER2', DragonType: 'Chemtech' }), E(4, 'DragonKill', 1200, { KillerName: 'ORDER2', DragonType: 'Hextech' }),
      E(5, 'DragonKill', 1900, { KillerName: 'CHAOS1', DragonType: 'Elder' }), E(6, 'HordeKill', 500, {}), E(7, 'HordeKill', 510, {}), E(8, 'HordeKill', 520, { KillerName: 'CHAOS1' }),
      E(9, 'BaronKill', 1500, { KillerName: 'Nobody' }), E(10, 'DragonKill', 2100, { KillerName: 'CHAOS1', DragonType: 'Elder' }),
    ], players: [...roster5('ORDER', 15, ['Ahri', 'Garen', 'Lee Sin', 'Jinx', 'Lux']), ...roster5('CHAOS', 16, ['Zed', 'Darius', 'Vi', 'Caitlyn', 'Thresh'])] }),
  ],
}
const playing = (id: string, body: unknown, locale: string) => [id, [
  frame('client', '', { running: true, phase: 'InProgress' }),
  frame('lcu', CHAMPIONS, roster),
  frame('lcu', '/riotclient/region-locale', { region: 'EUW', locale }),
  frame('lcu', '/system/v1/builds', { version: '16.24.1' }),
  frame('live', '/liveclientdata/allgamedata', body),
]]
const nows: [string, Record<string, unknown>][] = [
  ['plain', {}], ['since', { since: 700 }], ['future', { since: 5000 }], ['window', { window: 600 }],
  ['ask', { ask: ['Zhonya', '3031', 'eclipse', 'nothing here', 'Botas', '3157', ' warhammer '] }],
]
const catSets: Record<string, Record<string, any>> = { both: cats, none: {}, english: { en_US: cats.en_US } }
const games_: unknown[] = []
for (const [scenario, frames] of Object.entries(gameFrames)) {
  for (const f of frames) observe(`m-${scenario}`, f)
  for (const locale of ['es_ES', 'en_US']) {
    for (const [catSet, set] of Object.entries(catSets)) {
      if (scenario !== 'order' && catSet === 'english') continue
      if (scenario === 'broken' && (catSet !== 'both' || locale !== 'en_US')) continue
      G.__league.cats = set
      G.__league.latest = [playing(`m-${scenario}`, frames[frames.length - 1], locale)]
      for (const [label, args] of nows) {
        await run('league.now', { scenario, locale, catSet, label, ...args }, async () =>
          (await assist.now({ since: (args.since as number) ?? null, window: (args.window as number) ?? null, ask: (args.ask as string[]) ?? [], picture: null })).data)
      }
    }
  }
}
const catalogues = { en_US: rows(cats.en_US), es_ES: rows(cats.es_ES) }

process.stdout.write(`${JSON.stringify({ now: NOW, screens: G.__league.screens, catalogues, gameFrames, games, unfinished, latest, details, cases }, null, 1)}\n`)
TS
echo "wrote $here/league.json"
