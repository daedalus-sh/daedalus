import { Fragment, useState } from 'react'
import { When } from '../../../components/ago'
import { NUM_CELL } from '../../../components/modules/parts'
import { CELL_NAME, CELL_SUB, TABLE, TABLE_HEAD, TABLE_ROW_DENSE } from '../../../components/table'
import { CAPTION } from '../../../components/tokens'
import { Board, Chip, Measures } from '../../../components/viz'
import type { GameDetail, GameListItem } from '../../../core/league/read'
import { cn } from '../../../lib/cn'
import { compact, duration, num } from '../../../lib/format'
import { fetchLeagueGameFn } from '../../../server/league'
import { GameView } from './league-game'
import { modeName } from './league-live'
import { ChampIcon, KdaCell, kda, Result } from './league-parts'

// The games the client lists and the agent kept, newest first: how the
// recent ones went, and each one opened in place.

/** The games the form is read over. */
const FORM_GAMES = 20

/** A game without a result, started this recently, is taken to be in play. */
const PLAYING_MS = 90 * 60_000

export function FormBoard({ games }: { games: GameListItem[] }) {
  const recent = games
    .filter((g) => g.summary.result === 'win' || g.summary.result === 'loss')
    .slice(0, FORM_GAMES)
  if (recent.length === 0) return null
  const wins = recent.filter((g) => g.summary.result === 'win').length
  const sum = (f: (g: GameListItem) => number | null) => recent.reduce((t, g) => t + (f(g) ?? 0), 0)
  const k = sum((g) => g.summary.kills)
  const d = sum((g) => g.summary.deaths)
  const a = sum((g) => g.summary.assists)
  const cs = sum((g) => g.summary.cs)
  const mins = sum((g) => g.summary.durationSecs) / 60
  const champs = mostPlayed(recent)
  return (
    <Board title="Recent form" span={6} aside={`last ${String(recent.length)} games`}>
      <Measures
        items={[
          {
            k: 'Record',
            v: `${String(wins)}W ${String(recent.length - wins)}L`,
            tone: wins * 2 >= recent.length ? 'ok' : 'warn',
          },
          { k: 'Win rate', v: `${num((wins / recent.length) * 100)}%` },
          { k: 'KDA', v: kda(k, d, a) },
          { k: 'CS a minute', v: mins === 0 ? '—' : num(cs / mins, 1) },
        ]}
      />
      <div className="flex flex-wrap gap-1">
        {recent.map((g) => (
          <span
            key={g.gameId}
            title={`${g.summary.champion ?? ''} · ${g.summary.result === 'win' ? 'Victory' : 'Defeat'}`}
            className={cn(
              'size-3.5 rounded-[3px]',
              g.summary.result === 'win' ? 'bg-(--info)' : 'bg-(--danger) opacity-70',
            )}
          />
        ))}
      </div>
      <table className={TABLE}>
        <thead>
          <tr className={TABLE_HEAD}>
            <th className="text-left">Most played</th>
            <th className={NUM_CELL}>Games</th>
            <th className={NUM_CELL}>Won</th>
            <th className={NUM_CELL}>KDA</th>
          </tr>
        </thead>
        <tbody>
          {champs.map((c) => (
            <tr key={c.key} className={TABLE_ROW_DENSE}>
              <td>
                <span className="flex items-center gap-2">
                  <ChampIcon id={c.id} name={c.name} size={24} />
                  <span className={CELL_NAME}>{c.name}</span>
                </span>
              </td>
              <td className={NUM_CELL}>{c.games}</td>
              <td className={NUM_CELL}>{num((c.wins / c.games) * 100)}%</td>
              <td className={NUM_CELL}>{kda(c.k, c.d, c.a)}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </Board>
  )
}

function mostPlayed(games: GameListItem[]) {
  const by = new Map<
    string,
    {
      key: string
      id: number | null
      name: string
      games: number
      wins: number
      k: number
      d: number
      a: number
    }
  >()
  for (const g of games) {
    const key = String(g.summary.championId ?? g.summary.champion ?? '?')
    const c = by.get(key) ?? {
      key,
      id: g.summary.championId,
      name: g.summary.champion ?? '—',
      games: 0,
      wins: 0,
      k: 0,
      d: 0,
      a: 0,
    }
    c.games++
    if (g.summary.result === 'win') c.wins++
    c.k += g.summary.kills ?? 0
    c.d += g.summary.deaths ?? 0
    c.a += g.summary.assists ?? 0
    by.set(key, c)
  }
  return [...by.values()].sort((x, y) => y.games - x.games || y.wins - x.wins).slice(0, 4)
}

export function GamesBoard({ games }: { games: GameListItem[] }) {
  const [open, setOpen] = useState<GameDetail | null>(null)
  const [loading, setLoading] = useState<number | null>(null)
  const toggle = async (id: number) => {
    if (open?.gameId === id) {
      setOpen(null)
      return
    }
    setLoading(id)
    try {
      setOpen((await fetchLeagueGameFn({ data: { gameId: id } })) as GameDetail | null)
    } finally {
      setLoading(null)
    }
  }
  return (
    <Board title="Games" span={12} aside={`${String(games.length)} kept`}>
      {games.length === 0 ? (
        <p className={CAPTION}>
          No game yet: the match history fills this as soon as the client opens.
        </p>
      ) : (
        <table className={TABLE}>
          <thead>
            <tr className={TABLE_HEAD}>
              <th className="text-left">Champion</th>
              <th className="text-left">Result</th>
              <th className={NUM_CELL}>K / D / A</th>
              <th className={NUM_CELL}>CS</th>
              <th className={NUM_CELL}>Gold</th>
              <th className={NUM_CELL}>Duration</th>
              <th className="w-6" />
            </tr>
          </thead>
          <tbody>
            {games.map((g) => {
              const s = g.summary
              const isOpen = open?.gameId === g.gameId
              const perMin =
                s.cs != null && s.durationSecs ? num(s.cs / (s.durationSecs / 60), 1) : null
              // No result yet: the game is being played (its numbers are the live
              // board's, the row's are only the last saved), or it was left.
              const unfinished = s.result !== 'win' && s.result !== 'loss'
              const playing =
                unfinished &&
                g.startedAt !== null &&
                Date.now() - Date.parse(g.startedAt) < PLAYING_MS
              return (
                <Fragment key={g.gameId}>
                  <tr
                    className={cn(
                      TABLE_ROW_DENSE,
                      'cursor-pointer',
                      isOpen && 'bg-foreground/[0.03]',
                    )}
                    onClick={() => void toggle(g.gameId)}
                  >
                    <td>
                      <span className="flex items-center gap-2.5">
                        <ChampIcon id={s.championId} name={s.champion} size={34} />
                        <span>
                          <span className={`${CELL_NAME} flex items-center gap-1.5`}>
                            {s.champion ?? '—'}
                            {g.frames > 0 && <Chip tone="info">second by second</Chip>}
                          </span>
                          <span className={CELL_SUB}>
                            {s.queue ?? modeName(s.mode)} ·{' '}
                            {g.startedAt === null ? 'start unknown' : <When at={g.startedAt} />}
                          </span>
                        </span>
                      </span>
                    </td>
                    <td>
                      {unfinished ? (
                        <Chip tone={playing ? 'accent' : 'muted'}>
                          {playing ? 'Playing now' : 'Unfinished'}
                        </Chip>
                      ) : (
                        <Result result={s.result} />
                      )}
                    </td>
                    {unfinished ? (
                      <td colSpan={4} className={`${NUM_CELL} text-muted-foreground`}>
                        {playing ? 'the scoreboard above is live' : 'no result recorded'}
                      </td>
                    ) : (
                      <>
                        <td className={NUM_CELL}>
                          <KdaCell k={s.kills} d={s.deaths} a={s.assists} />
                        </td>
                        <td className={NUM_CELL}>
                          <span className="flex flex-col items-end leading-tight">
                            <span>{num(s.cs)}</span>
                            {perMin !== null && (
                              <span className="text-[0.7rem] text-muted-foreground">
                                {perMin} a min
                              </span>
                            )}
                          </span>
                        </td>
                        <td className={NUM_CELL}>{compact(s.gold)}</td>
                        <td className={NUM_CELL}>{duration(s.durationSecs)}</td>
                      </>
                    )}
                    <td className="text-right text-muted-foreground">
                      {loading === g.gameId ? '…' : isOpen ? '▾' : '▸'}
                    </td>
                  </tr>
                  {isOpen && open !== null && (
                    <tr>
                      <td colSpan={7} className="pt-1 pb-5">
                        <GameView g={open} />
                      </td>
                    </tr>
                  )}
                </Fragment>
              )
            })}
          </tbody>
        </table>
      )}
    </Board>
  )
}
