import type { GameSummary } from './summary'

// How a run of finished games went: the record, the averages, and the
// champions played most. Pure — the League page's "Recent form" board and
// the MCP's history read the same sums.

export type FormGame = { summary: GameSummary }

export type ChampionForm = {
  key: string
  id: number | null
  name: string
  games: number
  wins: number
  k: number
  d: number
  a: number
}

export type Form = {
  games: number
  wins: number
  k: number
  d: number
  a: number
  /** CS a minute over the run; null with no minutes played. */
  csPerMin: number | null
  champions: ChampionForm[]
}

/** The games that count: finished, with a result. */
export const finished = <G extends FormGame>(games: G[]): G[] =>
  games.filter((g) => g.summary.result === 'win' || g.summary.result === 'loss')

/** (K + A) / D, "Perfect" with no deaths. */
export function kda(k: number | null, d: number | null, a: number | null): string {
  if (k == null || d == null || a == null) return '—'
  if (d === 0) return 'Perfect'
  return ((k + a) / d).toFixed(2)
}

export function form(games: FormGame[], champions = 4): Form {
  const by = new Map<string, ChampionForm>()
  const f: Form = { games: games.length, wins: 0, k: 0, d: 0, a: 0, csPerMin: null, champions: [] }
  let cs = 0
  let secs = 0
  for (const { summary: s } of games) {
    const won = s.result === 'win'
    if (won) f.wins++
    f.k += s.kills ?? 0
    f.d += s.deaths ?? 0
    f.a += s.assists ?? 0
    cs += s.cs ?? 0
    secs += s.durationSecs ?? 0
    const key = String(s.championId ?? s.champion ?? '?')
    const c = by.get(key) ?? {
      key,
      id: s.championId,
      name: s.champion ?? '—',
      games: 0,
      wins: 0,
      k: 0,
      d: 0,
      a: 0,
    }
    c.games++
    if (won) c.wins++
    c.k += s.kills ?? 0
    c.d += s.deaths ?? 0
    c.a += s.assists ?? 0
    by.set(key, c)
  }
  f.csPerMin = secs === 0 ? null : cs / (secs / 60)
  f.champions = [...by.values()]
    .sort((x, y) => y.games - x.games || y.wins - x.wins)
    .slice(0, champions)
  return f
}
