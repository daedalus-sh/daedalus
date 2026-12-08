// What the League pages and the game list read out of the bodies the agent
// pushes — every shape here is Riot's, undocumented and unversioned, so each
// read is defensive and a field that is not there is null, never a throw.
// Pure: the ingest (core/league/) and the views both call it.

type J = Record<string, unknown>
/** A JSON value, as Riot sends it: what a server fn may hand the page. */
export type Json = string | number | boolean | null | Json[] | { [k: string]: Json }
const o = (v: unknown): J =>
  typeof v === 'object' && v !== null && !Array.isArray(v) ? (v as J) : {}
const a = (v: unknown): unknown[] => (Array.isArray(v) ? v : [])
const n = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null)
const s = (v: unknown): string | null => (typeof v === 'string' && v !== '' ? v : null)

export const LIVE_KEY = '/liveclientdata/allgamedata'
export const PHASE_KEYS = {
  gameflow: '/lol-gameflow/v1/session',
  champSelect: '/lol-champ-select/v1/session',
  eog: '/lol-end-of-game/v1/eog-stats-block',
  summoner: '/lol-summoner/v1/current-summoner',
  ranked: '/lol-ranked/v1/current-ranked-stats',
  lobby: '/lol-lobby/v2/lobby',
  search: '/lol-matchmaking/v1/search',
  history: '/lol-match-history/v1/products/lol/current-summoner/matches?begIndex=0&endIndex=19',
  builds: '/system/v1/builds',
  honor: '/lol-honor-v2/v1/profile',
  masteryScore: '/lol-champion-mastery/v1/local-player/champion-mastery-score',
  region: '/riotclient/region-locale',
  challenges: '/lol-challenges/v1/summary-player-data/local-player',
} as const

export type LivePlayer = {
  riotId: string
  champion: string
  team: string
  position: string | null
  level: number | null
  kills: number
  deaths: number
  assists: number
  cs: number
  wardScore: number
  isDead: boolean
  respawn: number | null
  items: { id: number; name: string; count: number; price: number; slot: number }[]
  itemGold: number
  spells: string[]
  keystone: string | null
  isBot: boolean
}

export type LiveTeam = { kills: number; itemGold: number; players: LivePlayer[] }

export type LiveEvent = { id: number; name: string; time: number; detail: Record<string, Json> }

export type LiveSummary = {
  gameTime: number
  mode: string | null
  map: string | null
  me: {
    riotId: string | null
    gold: number | null
    level: number | null
    stats: Record<string, Json>
    team: string | null
  }
  teams: Record<string, LiveTeam>
  events: LiveEvent[]
}

/**
 * What an item is worth, by id. The live game reports only the cost of an
 * item's last combine as its `price` (150 for a 3300 item), so a caller that
 * has Riot's catalogue (core/league/catalogue.ts) passes its totals.
 */
export type Worth = (id: number) => number | undefined

function player(p: J, worth?: Worth): LivePlayer {
  const sc = o(p.scores)
  const items = a(p.items).map((x) => {
    const i = o(x)
    return {
      id: n(i.itemID) ?? 0,
      name: s(i.displayName) ?? '',
      count: n(i.count) ?? 1,
      price: worth?.(n(i.itemID) ?? 0) ?? n(i.price) ?? 0,
      slot: n(i.slot) ?? 0,
    }
  })
  const sp = o(p.summonerSpells)
  return {
    riotId: s(p.riotId) ?? s(p.summonerName) ?? '?',
    champion: s(p.championName) ?? '?',
    team: s(p.team) ?? '?',
    position: s(p.position),
    level: n(p.level),
    kills: n(sc.kills) ?? 0,
    deaths: n(sc.deaths) ?? 0,
    assists: n(sc.assists) ?? 0,
    cs: n(sc.creepScore) ?? 0,
    wardScore: n(sc.wardScore) ?? 0,
    isDead: p.isDead === true,
    respawn: n(p.respawnTimer),
    items,
    itemGold: items.reduce((t, i) => t + i.price * i.count, 0),
    spells: [o(sp.summonerSpellOne).displayName, o(sp.summonerSpellTwo).displayName].flatMap((x) =>
      typeof x === 'string' ? [x] : [],
    ),
    keystone: s(o(o(p.runes).keystone).displayName),
    isBot: p.isBot === true,
  }
}

/** The live game, as /liveclientdata/allgamedata says it. */
export function liveSummary(body: unknown, worth?: Worth): LiveSummary | null {
  const b = o(body)
  const gd = o(b.gameData)
  const time = n(gd.gameTime)
  if (time === null) return null
  const ap = o(b.activePlayer)
  const players = a(b.allPlayers).map((p) => player(o(p), worth))
  const meId = s(ap.riotId) ?? s(ap.summonerName)
  const teams: Record<string, LiveTeam> = {}
  for (const p of players) {
    let t = teams[p.team]
    if (t === undefined) {
      t = { kills: 0, itemGold: 0, players: [] }
      teams[p.team] = t
    }
    t.kills += p.kills
    t.itemGold += p.itemGold
    t.players.push(p)
  }
  return {
    gameTime: time,
    mode: s(gd.gameMode),
    map: s(gd.mapName),
    me: {
      riotId: meId,
      gold: n(ap.currentGold),
      level: n(ap.level),
      stats: o(ap.championStats) as Record<string, Json>,
      team: players.find((p) => p.riotId === meId)?.team ?? null,
    },
    teams,
    events: a(o(b.events).Events).map((e) => {
      const ev = o(e)
      const { EventID, EventName, EventTime, ...detail } = ev
      return {
        id: n(EventID) ?? 0,
        name: s(EventName) ?? '?',
        time: n(EventTime) ?? 0,
        detail: detail as Record<string, Json>,
      }
    }),
  }
}

/** What the game list shows of one game. */
export type GameSummary = {
  champion: string | null
  championId: number | null
  mode: string | null
  queue: string | null
  result: 'win' | 'loss' | null
  kills: number | null
  deaths: number | null
  assists: number | null
  cs: number | null
  gold: number | null
  durationSecs: number | null
  startedAt: string | null
}

export const EMPTY_SUMMARY: GameSummary = {
  champion: null,
  championId: null,
  mode: null,
  queue: null,
  result: null,
  kills: null,
  deaths: null,
  assists: null,
  cs: null,
  gold: null,
  durationSecs: null,
  startedAt: null,
}

/** Fill what `prev` does not know from each source, the most authoritative last. */
export function gameSummary(
  prev: Partial<GameSummary>,
  src: {
    live?: unknown
    eog?: unknown
    detail?: unknown
    session?: unknown
    puuid?: string | null
  },
): GameSummary {
  const out: GameSummary = { ...EMPTY_SUMMARY, ...prev }
  const put = <K extends keyof GameSummary>(k: K, v: GameSummary[K] | null | undefined) => {
    if (v !== null && v !== undefined) out[k] = v
  }

  const session = o(o(src.session).gameData)
  if (src.session !== undefined) {
    const q = o(session.queue)
    put('mode', s(q.gameMode))
    put('queue', queueName(n(q.id)) ?? s(q.description) ?? s(q.type))
  }

  const live = src.live === undefined ? null : liveSummary(src.live)
  if (live !== null) {
    const me = Object.values(live.teams)
      .flatMap((t) => t.players)
      .find((p) => p.riotId === live.me.riotId)
    put('mode', live.mode)
    put('durationSecs', Math.round(live.gameTime))
    if (me !== undefined) {
      put('champion', me.champion)
      put('kills', me.kills)
      put('deaths', me.deaths)
      put('assists', me.assists)
      put('cs', me.cs)
    }
    const end = live.events.find((e) => e.name === 'GameEnd')
    const r = s(end?.detail.Result)
    if (r !== null) put('result', r === 'Win' ? 'win' : 'loss')
  }

  const eog = o(src.eog)
  if (src.eog !== undefined && n(eog.gameId) !== null) {
    const lp = o(eog.localPlayer)
    const st = o(lp.stats)
    put('champion', s(lp.championName))
    put('championId', n(lp.championId))
    put('mode', s(eog.gameMode))
    put('queue', s(o(eog.queueType).description) ?? s(eog.queueType))
    put('durationSecs', n(eog.gameLength))
    put('kills', n(st.CHAMPIONS_KILLED))
    put('deaths', n(st.NUM_DEATHS))
    put('assists', n(st.ASSISTS))
    const cs = n(st.MINIONS_KILLED)
    if (cs !== null) put('cs', cs + (n(st.NEUTRAL_MINIONS_KILLED) ?? 0))
    put('gold', n(st.GOLD_EARNED))
    if (typeof lp.isWinningTeam === 'boolean') put('result', lp.isWinningTeam ? 'win' : 'loss')
    else {
      const mine = a(eog.teams)
        .map(o)
        .find((t) => a(t.players).some((p) => n(o(p).summonerId) === n(lp.summonerId)))
      if (mine !== undefined && typeof mine.isWinningTeam === 'boolean')
        put('result', mine.isWinningTeam ? 'win' : 'loss')
    }
  }

  const d = o(src.detail)
  if (src.detail !== undefined && n(d.gameId) !== null) {
    put('mode', s(d.gameMode))
    put('queue', queueName(n(d.queueId)))
    put('durationSecs', n(d.gameDuration))
    const created = n(d.gameCreation)
    if (created !== null) put('startedAt', new Date(created).toISOString())
    const ident = a(d.participantIdentities)
      .map(o)
      .find((pi) => src.puuid != null && s(o(pi.player).puuid) === src.puuid)
    const pid = n(ident?.participantId)
    const part = a(d.participants)
      .map(o)
      .find((p) => pid !== null && n(p.participantId) === pid)
    if (part !== undefined) {
      const st = o(part.stats)
      put('championId', n(part.championId))
      put('kills', n(st.kills))
      put('deaths', n(st.deaths))
      put('assists', n(st.assists))
      const cs = n(st.totalMinionsKilled)
      if (cs !== null) put('cs', cs + (n(st.neutralMinionsKilled) ?? 0))
      put('gold', n(st.goldEarned))
      if (typeof st.win === 'boolean') put('result', st.win ? 'win' : 'loss')
    }
  }
  return out
}

/** The game id a body names, where it names one. */
export function gameIdOf(key: string, body: unknown): number | null {
  const b = o(body)
  if (key === PHASE_KEYS.gameflow) return positive(o(b.gameData).gameId)
  if (key === PHASE_KEYS.champSelect || key === PHASE_KEYS.eog) return positive(b.gameId)
  return null
}

function positive(v: unknown): number | null {
  const x = n(v)
  return x !== null && x > 0 ? x : null
}

/** The games the match history list names, newest first. */
export function historyGames(body: unknown): J[] {
  return a(o(o(body).games).games).map(o)
}

/** Riot's queue ids for the queues people play; another id is named by its number. */
const QUEUES: Record<number, string> = {
  400: 'Normal Draft',
  420: 'Ranked Solo/Duo',
  430: 'Normal Blind',
  440: 'Ranked Flex',
  450: 'ARAM',
  480: 'Swiftplay',
  490: 'Quickplay',
  700: 'Clash',
  830: 'Co-op vs AI (Intro)',
  840: 'Co-op vs AI (Beginner)',
  850: 'Co-op vs AI (Intermediate)',
  900: 'ARURF',
  1700: 'Arena',
  1900: 'URF',
}

export function queueName(id: number | null): string | null {
  if (id === null || id <= 0) return null
  return QUEUES[id] ?? `Queue ${String(id)}`
}
