import { useState } from 'react'
import { When } from '../../../components/ago'
import { NUM_CELL } from '../../../components/modules/parts'
import {
  CELL_NAME,
  CELL_QUIET,
  CELL_SUB,
  TABLE,
  TABLE_HEAD,
  TABLE_ROW_DENSE,
} from '../../../components/table'
import { CAPTION, SUB } from '../../../components/tokens'
import { Board, Chip, Facts, Trend } from '../../../components/viz'
import type { GameDetail, GameListItem } from '../../../core/league/read'
import { compact, duration, num } from '../../../lib/format'
import { fetchLeagueGameFn } from '../../../server/league'
import { JsonFold } from './league-raw'

// The kept games, newest first, and one of them opened: its numbers over
// time (rebuilt from the frames, for the last few games), its final
// scoreboard and every body kept for it.

export function GamesBoard({ games }: { games: GameListItem[] }) {
  const [open, setOpen] = useState<GameDetail | null>(null)
  const [loading, setLoading] = useState<number | null>(null)
  const show = async (id: number) => {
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
    <>
      <Board title="Games" span={12} aside={`${String(games.length)} kept`}>
        {games.length === 0 ? (
          <p className={CAPTION}>
            No game yet: the match history fills this as soon as the client opens.
          </p>
        ) : (
          <table className={TABLE}>
            <thead>
              <tr className={TABLE_HEAD}>
                <th className="text-left">Game</th>
                <th className="text-left">Result</th>
                <th className={NUM_CELL}>K / D / A</th>
                <th className={NUM_CELL}>CS</th>
                <th className={NUM_CELL}>Gold</th>
                <th className={NUM_CELL}>Length</th>
                <th className="text-left">Kept</th>
              </tr>
            </thead>
            <tbody>
              {games.map((g) => (
                <tr
                  key={g.gameId}
                  className={`${TABLE_ROW_DENSE} cursor-pointer`}
                  onClick={() => void show(g.gameId)}
                >
                  <td>
                    <p className={CELL_NAME}>
                      {g.summary.champion ??
                        (g.summary.championId === null ? '—' : `#${String(g.summary.championId)}`)}
                      {loading === g.gameId && ' …'}
                    </p>
                    <p className={CELL_SUB}>
                      {g.summary.queue ?? g.summary.mode ?? '—'} ·{' '}
                      {g.startedAt === null ? 'start unknown' : <When at={g.startedAt} />}
                    </p>
                  </td>
                  <td>
                    {g.summary.result === null ? (
                      <Chip>—</Chip>
                    ) : (
                      <Chip tone={g.summary.result === 'win' ? 'ok' : 'bad'}>
                        {g.summary.result}
                      </Chip>
                    )}
                  </td>
                  <td className={NUM_CELL}>
                    {num(g.summary.kills)} / {num(g.summary.deaths)} / {num(g.summary.assists)}
                  </td>
                  <td className={NUM_CELL}>{num(g.summary.cs)}</td>
                  <td className={NUM_CELL}>{compact(g.summary.gold)}</td>
                  <td className={NUM_CELL}>{duration(g.summary.durationSecs)}</td>
                  <td className={CELL_QUIET}>
                    {[
                      g.frames > 0 && `${String(g.frames)} frames`,
                      g.has.eog && 'stats',
                      g.has.detail && 'record',
                      g.has.timeline && 'timeline',
                    ]
                      .filter(Boolean)
                      .join(' · ')}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </Board>
      {open !== null && <GameBoard g={open} />}
    </>
  )
}

function GameBoard({ g }: { g: GameDetail }) {
  const series = g.series
  const mine = g.final?.me.team ?? null
  const first = series[0]
  const last = series.at(-1)
  const teams = last === undefined ? [] : Object.keys(last.teams)
  const ours = teams.find((t) => t === mine) ?? teams[0]
  const theirs = teams.find((t) => t !== ours)
  const team = (t: string | undefined) =>
    series.map((p) => (t === undefined ? 0 : (p.teams[t]?.itemGold ?? 0)))
  return (
    <Board
      title={`Game ${String(g.gameId)} · ${g.summary.champion ?? ''}`}
      span={12}
      aside={g.summary.result ?? undefined}
    >
      <Facts
        rows={[
          { k: 'Mode', v: g.summary.queue ?? g.summary.mode ?? '—' },
          { k: 'Started', v: g.startedAt === null ? '—' : <When at={g.startedAt} /> },
          { k: 'Length', v: duration(g.summary.durationSecs) },
          {
            k: 'K / D / A',
            v: `${num(g.summary.kills)} / ${num(g.summary.deaths)} / ${num(g.summary.assists)}`,
          },
          {
            k: 'Frames kept',
            v: g.keys.map((k) => `${k.key || k.kind} ×${String(k.count)}`).join(', ') || 'none',
          },
        ]}
      />
      {series.length < 2 ? (
        <p className={CAPTION}>
          No second-by-second record of this game: only the last few games keep one, and only games
          played while the agent was reading.
        </p>
      ) : (
        <>
          <p className={SUB}>Your team&apos;s item value</p>
          <Trend values={team(ours)} tone="ok" />
          <p className={SUB}>The enemy team&apos;s item value</p>
          <Trend values={team(theirs)} tone="warn" />
          <p className={SUB}>Your unspent gold</p>
          <Trend values={series.map((p) => p.me.gold ?? 0)} tone="accent" />
          <p className={SUB}>Your CS</p>
          <Trend values={series.map((p) => p.me.cs ?? 0)} />
          <p className={CAPTION}>
            {String(series.length)} points from {duration(Math.floor(first?.t ?? 0))} to{' '}
            {duration(Math.floor(last?.t ?? 0))}.
          </p>
        </>
      )}
      <JsonFold label="Final live state" value={g.bodies.live} />
      <JsonFold label="End-of-game stats" value={g.bodies.eog} />
      <JsonFold label="Match history record" value={g.bodies.detail} />
      <JsonFold label="Timeline" value={g.bodies.timeline} />
      <JsonFold label="Champion select" value={g.bodies.champSelect} />
      <JsonFold label="Gameflow session" value={g.bodies.session} />
      <JsonFold label="Series" value={series} />
    </Board>
  )
}
