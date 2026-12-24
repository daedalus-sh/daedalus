import { When } from '@daedalus/ui/components/ago'
import { NUM_CELL } from '@daedalus/ui/components/modules/parts'
import { RowOpens } from '@daedalus/ui/components/row-opens'
import {
  CELL_NAME,
  CELL_SUB,
  TABLE,
  TABLE_HEAD,
  TABLE_ROW_DENSE,
  TR_OPENS,
} from '@daedalus/ui/components/table'
import { CAPTION } from '@daedalus/ui/components/tokens'
import { Board, Chip, Measures } from '@daedalus/ui/components/viz'
import { cn } from '@daedalus/ui/lib/cn'
import { compact, duration, num } from '@daedalus/ui/lib/format'
import { Fragment, useState } from 'react'
import { finished, form } from './form'
import { GameView } from './game'
import { modeName } from './live'
import { ChampIcon, KdaCell, kda, Result } from './parts'
import type { GameDetail, GameListItem } from './read'
import { fetchLeagueGameFn } from './server'

// The games the client lists and the agent kept, newest first: how the
// recent ones went, and each one opened in place.

/** Not on a phone: an opened game says them. */
const WIDE = '@max-[40rem]/board:hidden'

/** The games the form is read over. */
const FORM_GAMES = 20

/** A game without a result, started this recently, is taken to be in play. */
const PLAYING_MS = 90 * 60_000

/** A game kept while the client was closed holds its champion's number alone. */
const champOf = (
  s: { champion: string | null; championId: number | null },
  names: Record<number, string>,
): string =>
  s.champion ?? (s.championId === null ? undefined : names[s.championId]) ?? 'No name yet'

export function FormBoard({
  games,
  names,
  wide,
}: {
  games: GameListItem[]
  names: Record<number, string>
  /** Nothing stands beside it. */
  wide: boolean
}) {
  const recent = finished(games).slice(0, FORM_GAMES)
  if (recent.length === 0) return null
  const f = form(recent)
  const { wins, k, d, a } = f
  const champs = f.champions
  return (
    <Board title="Recent form" span={wide ? 12 : 6} aside={`Last ${String(recent.length)} games`}>
      <Measures
        items={[
          {
            k: 'Record',
            v: `${String(wins)} won, ${String(recent.length - wins)} lost`,
          },
          { k: 'Win rate', v: `${num((wins / recent.length) * 100)}%` },
          { k: 'KDA', v: kda(k, d, a) },
          { k: 'CS a minute', v: f.csPerMin === null ? '—' : num(f.csPerMin, 1) },
        ]}
      />
      <div className="flex gap-1 py-2">
        {recent.map((g) => (
          <span
            key={g.gameId}
            title={`${champOf(g.summary, names)}, ${g.summary.result === 'win' ? 'won' : 'lost'}`}
            className={cn(
              'aspect-square min-w-0 max-w-3.5 flex-1 rounded-sm',
              g.summary.result === 'win' ? 'bg-foreground' : 'bg-input',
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
                  <ChampIcon id={c.id} name={c.name ?? names[c.id ?? -1] ?? null} size={24} />
                  <span className={CELL_NAME}>
                    {champOf({ champion: c.name, championId: c.id }, names)}
                  </span>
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

export function GamesBoard({
  games,
  names,
}: {
  games: GameListItem[]
  names: Record<number, string>
}) {
  const [open, setOpen] = useState<GameDetail | null>(null)
  const [loading, setLoading] = useState<number | null>(null)
  const [gone, setGone] = useState<number | null>(null)
  const toggle = async (id: number) => {
    if (open?.gameId === id) {
      setOpen(null)
      return
    }
    if (loading === id) return
    setLoading(id)
    setGone(null)
    try {
      const game = (await fetchLeagueGameFn({ data: { gameId: id } })) as GameDetail | null
      setOpen(game)
      if (game === null) setGone(id)
    } catch {
      setGone(id)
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
              <th className={cn(NUM_CELL, WIDE)}>CS</th>
              <th className={cn(NUM_CELL, WIDE)}>Gold</th>
              <th className={cn(NUM_CELL, WIDE)}>Length</th>
              <th className="w-8" />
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
                    className={cn(TABLE_ROW_DENSE, TR_OPENS)}
                    onClick={() => void toggle(g.gameId)}
                  >
                    <td>
                      <span className="flex items-center gap-2.5">
                        <ChampIcon
                          id={s.championId}
                          name={s.champion ?? names[s.championId ?? -1] ?? null}
                          size={34}
                        />
                        <span className="min-w-0">
                          <span className={`${CELL_NAME} flex flex-wrap items-center gap-x-1.5`}>
                            {champOf(s, names)}
                            {g.frames > 0 && (
                              <Chip tone="info" title="Kept second by second">
                                In detail
                              </Chip>
                            )}
                          </span>
                          {/* On a phone the day goes on a line of its own. */}
                          <span
                            className={cn(
                              CELL_SUB,
                              '@max-[40rem]/board:whitespace-normal @max-[40rem]/board:[&>*]:block',
                            )}
                          >
                            <span>
                              {s.queue ?? modeName(s.mode)}
                              {g.startedAt !== null && (
                                <span className="@max-[40rem]/board:hidden">, </span>
                              )}
                            </span>
                            {g.startedAt !== null && (
                              <span className="whitespace-nowrap">
                                <When at={g.startedAt} />
                              </span>
                            )}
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
                        {playing ? 'Its score is above' : 'No result kept'}
                      </td>
                    ) : (
                      <>
                        <td className={NUM_CELL}>
                          <KdaCell k={s.kills} d={s.deaths} a={s.assists} />
                        </td>
                        <td className={cn(NUM_CELL, WIDE)}>
                          <span className="flex flex-col items-end leading-tight">
                            <span>{num(s.cs)}</span>
                            {perMin !== null && (
                              <span className="text-axis text-muted-foreground">
                                {perMin} a min
                              </span>
                            )}
                          </span>
                        </td>
                        <td className={cn(NUM_CELL, WIDE)}>{compact(s.gold)}</td>
                        <td className={cn(NUM_CELL, WIDE)}>{duration(s.durationSecs)}</td>
                      </>
                    )}
                    <td className="text-right text-muted-foreground">
                      <RowOpens
                        open={isOpen}
                        busy={loading === g.gameId}
                        label={`The game as ${champOf(s, names)}`}
                      />
                    </td>
                  </tr>
                  {gone === g.gameId && (
                    <tr>
                      <td colSpan={7} className="pb-3 text-muted-foreground text-ui" role="status">
                        This game could not be read now.
                      </td>
                    </tr>
                  )}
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
