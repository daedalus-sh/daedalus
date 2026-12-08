// What the League MCP server (host/mcp/league.ts) answers with: one function
// per tool, each gathering the frames it needs and handing back a small,
// already-computed answer. The sums are in lib/league/ (brief, objectives,
// items, form); this file only chooses the machine, reads its newest frames
// from memory and puts the pieces together.
//
// Read-only, and only what the player's own client shows them: the same
// rule as the agent that reads it (agent/src/node/league/).

import { rankedQueues, scoreboard } from '../../lib/league/board'
import { brief } from '../../lib/league/brief'
import { finished, form, kda } from '../../lib/league/form'
import { damageKind, findItem, mix, openPaths, quote } from '../../lib/league/items'
import { LIVE_KEY, liveSummary, PHASE_KEYS, queueName } from '../../lib/league/summary'
import { type Latest, latest } from './ingest'

type J = Record<string, unknown>
const o = (v: unknown): J =>
  typeof v === 'object' && v !== null && !Array.isArray(v) ? (v as J) : {}
const a = (v: unknown): unknown[] => (Array.isArray(v) ? v : [])
const n = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null)
const s = (v: unknown): string | null => (typeof v === 'string' && v !== '' ? v : null)

const CHAMPIONS = '/lol-champions/v1/owned-champions-minimal'
const MASTERY = '/lol-champion-mastery/v1/local-player/champion-mastery'
const SETTINGS = '/lol-game-settings/v1/game-settings'

const PHASE: Record<string, string> = {
  None: 'in the client',
  Lobby: 'in a lobby',
  Matchmaking: 'in queue',
  ReadyCheck: 'match found',
  ChampSelect: 'champion select',
  GameStart: 'loading into the game',
  InProgress: 'in game',
  Reconnect: 'reconnecting',
  WaitingForStats: 'game over, waiting for stats',
  PreEndOfGame: 'game over',
  EndOfGame: 'game over',
}

/** One machine's newest frames, with the lookups every tool wants. */
type Machine = {
  id: string
  body: (kind: string, key: string) => unknown
  at: (kind: string, key: string) => string | null
  phase: string | null
  running: boolean
  /** Champion id → name, and name → classes, from the client's own list. */
  names: Record<number, string>
  kinds: Record<string, string[]>
  patch: string | null
  locale: string
}

function machineOf(id: string, frames: Map<string, Latest>): Machine {
  const get = (kind: string, key: string) => frames.get(`${kind}\u0000${key}`)
  const client = o(get('client', '')?.body)
  const names: Record<number, string> = {}
  const kinds: Record<string, string[]> = {}
  for (const c of a(get('lcu', CHAMPIONS)?.body).map(o)) {
    const id = n(c.id)
    const name = s(c.name)
    if (id === null || name === null) continue
    // Special modes add copies of a champion under high ids; the first is the one.
    if (kinds[name] === undefined) {
      kinds[name] = a(c.roles).flatMap((r) => (typeof r === 'string' ? [r] : []))
    }
    names[id] = name
  }
  const version = s(o(get('lcu', PHASE_KEYS.builds)?.body).version)
  const m = version === null ? null : /^(\d+)\.(\d+)/.exec(version)
  return {
    id,
    body: (kind, key) => get(kind, key)?.body ?? null,
    at: (kind, key) => get(kind, key)?.at ?? null,
    phase: client.running === true ? s(client.phase) : null,
    running: client.running === true,
    names,
    kinds,
    patch: m === null ? null : `${m[1]}.${m[2]}`,
    locale: s(o(get('lcu', PHASE_KEYS.region)?.body).locale) ?? 'en_US',
  }
}

/** The machine to answer about: the one in a game, else the one whose client runs. */
async function machine(): Promise<Machine | null> {
  const all = [...(await latest())].map(([id, frames]) => machineOf(id, frames))
  return (
    all.find((m) => m.body('live', LIVE_KEY) !== null) ??
    all.find((m) => m.running) ??
    all[0] ??
    null
  )
}

const NOT_SEEN = {
  state: 'no machine has reported League of Legends yet',
  hint: 'The Daedalus agent reads the client once it is open on a machine.',
}

/** Where things stand, and which tool to reach for next. */
export async function status() {
  const m = await machine()
  if (m === null) return NOT_SEEN
  const { readGames } = await import('./read')
  const { screenMeta } = await import('./screen')
  const sum = o(m.body('lcu', PHASE_KEYS.summoner))
  const lobby = o(m.body('lcu', PHASE_KEYS.lobby))
  const search = o(m.body('lcu', PHASE_KEYS.search))
  const games = finished((await readGames(50)).games).slice(0, 20)
  const f = form(games, 5)
  const inGame = m.body('live', LIVE_KEY) !== null
  const shot = screenMeta(m.id)
  const queueing = m.phase === 'Lobby' || m.phase === 'Matchmaking' || m.phase === 'ReadyCheck'
  return {
    state: m.running ? (PHASE[m.phase ?? ''] ?? m.phase ?? 'running') : 'the client is closed',
    next: inGame
      ? 'league.live for the game; league.shop before a purchase; league.screen to look'
      : m.phase === 'ChampSelect'
        ? 'league.draft for the picks and bans'
        : 'league.history for past games',
    patch: m.patch,
    account: {
      riotId: `${s(sum.gameName) ?? '?'}#${s(sum.tagLine) ?? ''}`,
      level: n(sum.summonerLevel),
      region: s(o(m.body('lcu', PHASE_KEYS.region)).region),
      ranked: rankedQueues(m.body('lcu', PHASE_KEYS.ranked)).map((q) => ({
        queue: q.name,
        rank:
          q.tier === null ? 'unranked' : `${q.tier} ${q.division ?? ''} ${String(q.lp)} LP`.trim(),
        wins: q.wins,
        losses: q.losses,
      })),
    },
    ...(queueing
      ? {
          queue: {
            name: queueName(n(o(lobby.gameConfig).queueId)),
            waitedSecs: n(search.timeInQueue),
            usualSecs: n(search.estimatedQueueTime),
          },
        }
      : {}),
    form:
      f.games === 0
        ? null
        : {
            games: f.games,
            record: `${String(f.wins)}W ${String(f.games - f.wins)}L`,
            kda: kda(f.k, f.d, f.a),
            csPerMin: f.csPerMin === null ? null : Number(f.csPerMin.toFixed(1)),
            mostPlayed: f.champions.map((c) => ({
              champion: c.name,
              games: c.games,
              wins: c.wins,
              kda: kda(c.k, c.d, c.a),
            })),
          },
    picture:
      shot === null
        ? null
        : {
            ageSecs: Math.round((Date.now() - Date.parse(shot.at)) / 1000),
            size: `${String(shot.width)}x${String(shot.height)}`,
          },
  }
}

const notInGame = (m: Machine | null) =>
  m === null
    ? NOT_SEEN
    : {
        state: m.running ? (PHASE[m.phase ?? ''] ?? 'running') : 'the client is closed',
        hint: 'No game is being played. league.status says what is.',
      }

/** The game being played, as lib/league/brief.ts tells it. */
export async function live(args: { since: number | null; window: number | null }) {
  const m = await machine()
  const raw = m?.body('live', LIVE_KEY) ?? null
  const summary = raw === null ? null : liveSummary(raw)
  if (m === null || summary === null) return notInGame(m)
  const { catalogue } = await import('./catalogue')
  const { changes } = await import('./track')
  return brief({
    live: summary,
    raw,
    kinds: m.kinds,
    cat: await catalogue(m.patch, m.locale),
    changes: changes(m.id),
    // A cursor from another game (later than this one's clock) is no cursor.
    since: args.since !== null && args.since <= summary.gameTime ? args.since : null,
    window: args.window ?? undefined,
  })
}

/** What the player can buy, and what the other team's bags say to buy against. */
export async function shop(args: { ask: string[] }) {
  const m = await machine()
  const raw = m?.body('live', LIVE_KEY) ?? null
  const summary = raw === null ? null : liveSummary(raw)
  if (m === null || summary === null) return notInGame(m)
  const { catalogue } = await import('./catalogue')
  const cat = await catalogue(m.patch, m.locale)
  if (cat === null) {
    return { state: "Riot's item catalogue could not be fetched; try again in a minute." }
  }
  const english = m.locale === 'en_US' ? cat : await catalogue(m.patch, 'en_US')
  const players = Object.values(summary.teams).flatMap((t) => t.players)
  const me = players.find((p) => p.riotId === summary.me.riotId)
  const gold = Math.floor(summary.me.gold ?? 0)
  const owned = (me?.items ?? []).flatMap((i) => Array<number>(i.count).fill(i.id))
  const enemies = players.filter((p) => p.team !== summary.me.team)
  const theirs = mix(
    cat,
    enemies.flatMap((p) => p.items),
  )
  const damage = theirs.physical + theirs.magic
  const st = summary.me.stats as Record<string, number | undefined>
  return {
    gold,
    bag: (me?.items ?? []).map((i) => ({ item: i.name, worth: i.price * i.count })),
    freeSlots: 6 - (me?.items ?? []).filter((i) => i.slot < 6).length,
    /** The finished items the parts you hold build into, the cheapest to finish first. */
    finishing: openPaths(cat, owned, gold),
    ...(args.ask.length === 0
      ? {}
      : {
          asked: args.ask.map((q) => {
            const it = findItem(english === null ? [cat] : [cat, english], q)
            return it === null ? { asked: q, found: false } : quote(cat, it, owned, gold)
          }),
        }),
    against: {
      /** Share of the enemy's damage gold, by the items they hold. */
      damage:
        damage === 0
          ? null
          : {
              physical: `${String(Math.round((theirs.physical / damage) * 100))}%`,
              magic: `${String(Math.round((theirs.magic / damage) * 100))}%`,
            },
      yourDefences: {
        armor: Math.round(st.armor ?? 0),
        magicResist: Math.round(st.magicResist ?? 0),
      },
      enemies: enemies.map((p) => {
        const mx = mix(cat, p.items)
        return {
          champion: p.champion,
          type: m.kinds[p.champion]?.join('/') ?? null,
          builds: damageKind(mx),
          armorGold: mx.armor,
          magicResistGold: mx.magicResist,
          healthGold: mx.health,
          items: p.items.filter((i) => i.price > 0).map((i) => i.name),
        }
      }),
    },
    note: "Item names are in the language of the client. `finishing` and `asked` are sums over prices; the choice is the player's.",
  }
}

/** Champion select: the picks, the bans, the clock, and the player's own champions. */
export async function draft() {
  const m = await machine()
  if (m === null) return NOT_SEEN
  const b = o(m.body('lcu', PHASE_KEYS.champSelect))
  if (m.phase !== 'ChampSelect' || a(b.myTeam).length === 0) {
    return {
      state: PHASE[m.phase ?? ''] ?? 'the client is closed',
      hint: 'Not in champion select.',
    }
  }
  const { readGames } = await import('./read')
  const me = n(b.localPlayerCellId)
  const name = (id: unknown) => {
    const x = n(id)
    return x === null || x <= 0 ? null : (m.names[x] ?? `#${String(x)}`)
  }
  const seat = (x: unknown) => {
    const p = o(x)
    const picked = name(p.championId)
    const hover = name(p.championPickIntent)
    const champion = picked ?? hover
    return {
      ...(n(p.cellId) === me ? { you: true } : {}),
      role: s(p.assignedPosition),
      champion,
      ...(champion === null ? {} : { type: m.kinds[champion]?.join('/') ?? null }),
      ...(picked === null && hover !== null ? { hovering: true } : {}),
    }
  }
  const turns = a(b.actions)
    .flatMap((round) => a(round).map(o))
    .filter((x) => x.isInProgress === true)
  const timer = o(b.timer)
  const bans = o(b.bans)
  const list = (v: unknown) => a(v).flatMap((id) => name(id) ?? [])
  const played = form(finished((await readGames(200)).games), 50).champions
  const mastery = a(m.body('lcu', MASTERY))
    .map(o)
    .sort((x, y) => (n(y.championPoints) ?? 0) - (n(x.championPoints) ?? 0))
    .slice(0, 15)
    .map((c) => {
      const champion = name(c.championId)
      const rec = played.find((p) => p.name === champion)
      const last = n(c.lastPlayTime)
      return {
        champion,
        mastery: n(c.championLevel),
        points: n(c.championPoints),
        lastPlayedDaysAgo: last === null ? null : Math.round((Date.now() - last) / 86_400_000),
        ...(rec === undefined
          ? {}
          : {
              kept: `${String(rec.wins)}W ${String(rec.games - rec.wins)}L, ${kda(rec.k, rec.d, rec.a)} KDA`,
            }),
      }
    })
  return {
    phase: s(timer.phase),
    secondsLeft: Math.round((n(timer.adjustedTimeLeftInPhase) ?? 0) / 1000),
    yourTurn: turns.some((x) => n(x.actorCellId) === me)
      ? s(turns.find((x) => n(x.actorCellId) === me)?.type)
      : null,
    yourTeam: a(b.myTeam).map(seat),
    theirTeam: a(b.theirTeam).map(seat),
    bans: { yours: list(bans.myTeamBans), theirs: list(bans.theirTeamBans) },
    /** The player's most-played champions, by mastery, with their record in the kept games. */
    yourChampions: mastery,
  }
}

/** The kept games, newest first, and how the recent ones went. */
export async function history(args: { limit: number }) {
  const { readGames } = await import('./read')
  const games = finished((await readGames(Math.max(args.limit, 20))).games)
  const f = form(games.slice(0, 20), 5)
  return {
    form: {
      games: f.games,
      record: `${String(f.wins)}W ${String(f.games - f.wins)}L`,
      kda: kda(f.k, f.d, f.a),
      csPerMin: f.csPerMin === null ? null : Number(f.csPerMin.toFixed(1)),
      mostPlayed: f.champions.map((c) => ({
        champion: c.name,
        games: c.games,
        wins: c.wins,
        kda: kda(c.k, c.d, c.a),
      })),
    },
    games: games.slice(0, args.limit).map((g) => ({
      gameId: g.gameId,
      when: g.startedAt,
      queue: g.summary.queue ?? g.summary.mode,
      champion: g.summary.champion,
      result: g.summary.result,
      kda: `${String(g.summary.kills)}/${String(g.summary.deaths)}/${String(g.summary.assists)}`,
      cs: g.summary.cs,
      gold: g.summary.gold,
      minutes: g.summary.durationSecs === null ? null : Math.round(g.summary.durationSecs / 60),
      ...(g.frames > 0 ? { secondBySecond: true } : {}),
    })),
  }
}

/** One finished game: both teams' final scoreboard and, when kept, how the lead moved. */
export async function match(args: { gameId: number }) {
  const { readGame } = await import('./read')
  const g = await readGame(args.gameId)
  if (g === null)
    throw new Error(`No game ${String(args.gameId)} is kept. league.history lists them.`)
  const m = await machine()
  const board = g.board ?? scoreboard(g.bodies.detail, null)
  const mine = g.final?.me.team ?? null
  const lead = g.series
    .filter((_, i, all) => i % Math.max(1, Math.floor(all.length / 12)) === 0)
    .map((p) => {
      const [ours, theirs] = Object.entries(p.teams).sort(
        ([x], [y]) => Number(y === mine) - Number(x === mine),
      )
      return {
        minute: Math.round(p.t / 60),
        itemValueLead: (ours?.[1].itemGold ?? 0) - (theirs?.[1].itemGold ?? 0),
        kills: `${String(ours?.[1].kills ?? 0)}-${String(theirs?.[1].kills ?? 0)}`,
        yourCs: p.me.cs,
      }
    })
  return {
    gameId: g.gameId,
    when: g.startedAt,
    queue: g.summary.queue ?? g.summary.mode,
    result: g.summary.result,
    minutes: g.summary.durationSecs === null ? null : Math.round(g.summary.durationSecs / 60),
    teams:
      board === null
        ? null
        : board.teams.map((t, i) => ({
            team: i === 0 ? 'yours' : 'theirs',
            won: t.win,
            kills: t.kills,
            gold: t.gold,
            towers: t.towers,
            dragons: t.dragons,
            barons: t.barons,
            players: t.players.map((p) => ({
              ...(p.me ? { you: true } : {}),
              champion:
                p.championId === null
                  ? null
                  : (m?.names[p.championId] ?? `#${String(p.championId)}`),
              level: p.level,
              kda: `${String(p.kills)}/${String(p.deaths)}/${String(p.assists)}`,
              cs: p.cs,
              gold: p.gold,
              damage: p.damage,
              vision: p.vision,
            })),
          })),
    ...(lead.length > 1 ? { howItWent: lead } : {}),
  }
}

/** The game's picture, whole or one part of it, with how old it is. */
export async function screen(args: {
  view: 'full' | 'minimap' | 'hud' | 'scores'
  region: [number, number, number, number] | null
}) {
  const m = await machine()
  if (m === null) return null
  const { screenSince } = await import('./screen')
  const shot = screenSince(m.id, null)
  if (shot === null) return null
  const { cut, regionOf } = await import('./picture')
  const hud = o(o(m.body('lcu', SETTINGS)).HUD)
  const region =
    args.region ??
    (args.view === 'full'
      ? null
      : regionOf(args.view, shot.width, shot.height, {
          minimapScale: n(hud.MinimapScale),
          flipped: hud.FlipMiniMap === true,
        }))
  const picture = cut(shot, region)
  return {
    picture,
    ageSecs: Math.round((Date.now() - Date.parse(shot.at)) / 1000),
    window: `${String(shot.width)}x${String(shot.height)}`,
    view: args.region === null ? args.view : 'region',
  }
}

/**
 * Everything known right now, in one answer: the one call a reader makes
 * while the player plays. In a game it is the brief with the shop's sums
 * folded in; in champion select, the draft; otherwise where things stand.
 * `picture` adds the game's newest picture to the same answer, so a reader
 * that wants to look does not pay for a second round trip.
 */
export async function now(args: {
  since: number | null
  window: number | null
  ask: string[]
  picture: 'full' | 'minimap' | 'hud' | 'scores' | null
}) {
  const m = await machine()
  if (m === null) return { data: NOT_SEEN, picture: null }
  if (m.body('live', LIVE_KEY) !== null) {
    const [game, sums, picture] = await Promise.all([
      live({ since: args.since, window: args.window }),
      shop({ ask: args.ask }),
      args.picture === null ? null : screen({ view: args.picture, region: null }).catch(() => null),
    ])
    // The brief already carries the gold and the bag; the shop adds its sums.
    const { gold: _gold, bag: _bag, note: _note, state, ...rest } = sums as Record<string, unknown>
    return {
      data: {
        state: 'in game',
        ...game,
        shop: state === undefined ? rest : { unavailable: state },
      },
      picture,
    }
  }
  if (m.phase === 'ChampSelect') {
    return { data: { state: 'champion select', draft: await draft() }, picture: null }
  }
  return { data: await status(), picture: null }
}
