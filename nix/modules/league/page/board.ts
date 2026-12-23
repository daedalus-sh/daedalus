// The parts of a game the page draws beyond the summary: the final
// scoreboard out of the match history's record, the ranked queues by the
// names people use, and where the pictures of champions, items and profile
// icons are. Pure and defensive like summary.ts — Riot's shapes, read with
// a dash for anything missing.

type J = Record<string, unknown>
const o = (v: unknown): J =>
  typeof v === 'object' && v !== null && !Array.isArray(v) ? (v as J) : {}
const a = (v: unknown): unknown[] => (Array.isArray(v) ? v : [])
const n = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null)
const s = (v: unknown): string | null => (typeof v === 'string' && v !== '' ? v : null)

export type BoardPlayer = {
  championId: number | null
  name: string
  me: boolean
  level: number | null
  kills: number
  deaths: number
  assists: number
  cs: number
  gold: number
  damage: number
  vision: number
  items: number[]
}

export type BoardTeam = {
  teamId: number
  win: boolean | null
  kills: number
  gold: number
  towers: number | null
  dragons: number | null
  barons: number | null
  players: BoardPlayer[]
}

export type Scoreboard = { teams: BoardTeam[]; patch: string | null }

/** "16.23.843.1362" → "16.23". */
export function patchOf(version: string | null): string | null {
  const m = version === null ? null : /^(\d+)\.(\d+)/.exec(version)
  return m === null ? null : `${m[1]}.${m[2]}`
}

/** The ranked queues by the names the client shows; null for one nobody plays. */
const RANKED: Record<string, string> = {
  RANKED_SOLO_5x5: 'Solo/Duo',
  RANKED_FLEX_SR: 'Flex',
  RANKED_TFT: 'TFT',
  RANKED_TFT_DOUBLE_UP: 'TFT Double Up',
  RANKED_TFT_TURBO: 'TFT Hyper Roll',
}

export type RankedQueue = {
  name: string
  tier: string | null
  division: string | null
  lp: number
  wins: number
  losses: number
}

/**
 * The ranked queues worth a row: Solo/Duo and Flex always (unranked says
 * something there), the others only once played.
 */
export function rankedQueues(ranked: unknown): RankedQueue[] {
  const out: RankedQueue[] = []
  for (const q of a(o(ranked).queues).map(o)) {
    const type = s(q.queueType)
    const name = type === null ? null : (RANKED[type] ?? null)
    if (name === null) continue
    const wins = n(q.wins) ?? 0
    const losses = n(q.losses) ?? 0
    const tier = s(q.tier)
    const placed = tier !== null && tier !== 'NONE'
    const core = type === 'RANKED_SOLO_5x5' || type === 'RANKED_FLEX_SR'
    if (!core && !placed && wins + losses === 0) continue
    out.push({
      name,
      tier: placed ? tier : null,
      division: placed && s(q.division) !== 'NA' ? s(q.division) : null,
      lp: n(q.leaguePoints) ?? 0,
      wins,
      losses,
    })
  }
  return out
}

/** "BRONZE" → "Bronze". */
export function title(word: string | null | undefined): string {
  if (typeof word !== 'string') return ''
  return word.charAt(0).toUpperCase() + word.slice(1).toLowerCase()
}

// The pictures: CommunityDragon serves the client's own assets by id;
// Data Dragon serves items by patch. Both are public CDNs the browser loads
// (the CSP allows https images), never the box.
const CDRAGON = 'https://raw.communitydragon.org/latest/plugins/rcp-be-lol-game-data/global/default'

export const championIcon = (id: number): string => `${CDRAGON}/v1/champion-icons/${String(id)}.png`

export const profileIcon = (id: number): string => `${CDRAGON}/v1/profile-icons/${String(id)}.jpg`

export const itemIcon = (id: number, patch: string): string =>
  `https://ddragon.leagueoflegends.com/cdn/${patch}.1/img/item/${String(id)}.png`
