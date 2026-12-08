import { Fragment, useState } from 'react'
import { When } from '../../../components/ago'
import { NUM_CELL } from '../../../components/modules/parts'
import { usePoll } from '../../../components/poll'
import { ServiceHead } from '../../../components/service-head'
import { CELL_NAME, CELL_SUB, TABLE, TABLE_HEAD, TABLE_ROW_DENSE } from '../../../components/table'
import { CAPTION, FOOT, MONO } from '../../../components/tokens'
import { Board, BoardGrid, Chip, Facts, type Tone } from '../../../components/viz'
import type { AoeGame, AoeListItem, AoeMachine } from '../../../core/aoe/read'
import { clockText } from '../../../lib/aoe/analysis'
import { cn } from '../../../lib/cn'
import { ago, bytes, compact } from '../../../lib/format'
import { fetchAoeGameFn, fetchAoeGamesFn, fetchAoeLiveFn } from '../../../server/aoe'
import type { GamingData } from '../data'
import { GameBoards } from './aoe-game'
import { ScreenBoard } from './league-screen'

/**
 * Age of Empires II: Definitive Edition, as the machines' agents read it
 * from the recording the game writes while a game is played
 * (agent/src/node/aoe/). During a game the page leads with the picture of
 * the screen and the game so far; otherwise with the kept games, each opened
 * in place. It reads the live half every three seconds — the game is a slow
 * one, and its recording grows every few — and the list every fifteen.
 */
export function AoeView({ data }: { data: Extract<GamingData, { tab: 'aoe' }> }) {
  const [live, setLive] = useState(data.live)
  const [games, setGames] = useState({ games: data.games, storage: data.storage })
  usePoll(
    async () => {
      setLive(await fetchAoeLiveFn())
    },
    3000,
    true,
  )
  usePoll(
    async () => {
      setGames(await fetchAoeGamesFn())
    },
    15_000,
    true,
  )
  const playing = live.machines.find((m) => m.playing !== null) ?? null
  const m = playing ?? live.machines[0] ?? null
  return (
    <>
      <Head m={m} game={live.game} />
      {m === null && (
        <p className={CAPTION}>
          No machine has reported Age of Empires yet. A Windows or macOS machine running agent 0.35
          or later looks for the game's recordings by itself; this page fills when it finds them.
        </p>
      )}
      <BoardGrid>
        {m !== null && <ScreenBoard m={m} game="aoe" alt="The Age of Empires game window" />}
        {live.game !== null && <GameBoards game={live.game} />}
        <GamesBoard games={games.games} playing={live.game?.key ?? null} />
        <ReaderBoard machines={live.machines} storage={games.storage} kept={live.gamesKept} />
      </BoardGrid>
    </>
  )
}

function Head({ m, game }: { m: AoeMachine | null; game: AoeGame | null }) {
  const verdict: { label: string; tone: Tone } =
    m === null
      ? { label: 'not seen', tone: 'muted' }
      : m.error !== null
        ? { label: 'reader failing', tone: 'warn' }
        : !m.found
          ? { label: 'no recordings found', tone: 'muted' }
          : game?.live
            ? { label: `in a game · ${clockText(game.analysis.clock)}`, tone: 'ok' }
            : { label: 'not playing', tone: 'ok' }
  return (
    <ServiceHead
      logo="/icon-age-of-empires.svg"
      name="Age of Empires II"
      version={game === null ? null : `build ${String(game.lobby.build)}`}
      versionNote={m === null ? undefined : `on ${m.name}`}
      verdict={verdict}
      compare={
        m === null
          ? []
          : [
              { k: 'Last heard', v: ago(m.at, Date.now()), note: `from the agent on ${m.name}` },
              {
                k: 'Recordings',
                v: String(m.recordings),
                note: m.dirs[0] ?? 'no savegame folder found',
              },
              ...(m.error === null ? [] : [{ k: 'Failing', v: 'reader', note: m.error }]),
            ]
      }
      lede="What the agent reads from the recording the game writes during every game: the lobby, the map, every command of every player, and the game's own figures, a few seconds behind the game."
    />
  )
}

function GamesBoard({ games, playing }: { games: AoeListItem[]; playing: string | null }) {
  const [open, setOpen] = useState<AoeGame | null>(null)
  const toggle = async (key: string) => {
    if (open?.key === key) {
      setOpen(null)
      return
    }
    setOpen(await fetchAoeGameFn({ data: { key } }))
  }
  return (
    <Board title="Games" span={12} aside={`${String(games.length)} kept`}>
      {games.length === 0 ? (
        <p className={CAPTION}>
          No game yet: the recordings already on the machine arrive first, the newest twenty, then
          each game as it is played.
        </p>
      ) : (
        <table className={TABLE}>
          <thead>
            <tr className={TABLE_HEAD}>
              <th className="text-left">Game</th>
              <th className="text-left">Players</th>
              <th className={NUM_CELL}>Length</th>
              <th className={NUM_CELL}>Operations</th>
            </tr>
          </thead>
          <tbody>
            {games.map((g) => {
              const s = g.summary
              const isOpen = open?.key === g.key
              return (
                <Fragment key={g.key}>
                  <tr
                    className={cn(
                      TABLE_ROW_DENSE,
                      'cursor-pointer',
                      isOpen && 'bg-foreground/[0.03]',
                    )}
                    onClick={() => void toggle(g.key)}
                  >
                    <td>
                      <span className={`${CELL_NAME} flex items-center gap-1.5`}>
                        {s.map ?? 'Unknown map'}
                        {g.key === playing && <Chip tone="accent">Playing now</Chip>}
                        {s.ranked === true && <Chip>ranked</Chip>}
                        {s.ended === false && g.key !== playing && <Chip>no ending recorded</Chip>}
                      </span>
                      <span className={CELL_SUB}>
                        {g.startedAt === null ? 'start unknown' : <When at={g.startedAt} />}
                      </span>
                    </td>
                    <td>
                      {(s.players ?? []).map((p) => (
                        <span key={p.number} className="mr-4 inline-flex items-baseline gap-1.5">
                          <span className={cn(p.me && '[font-weight:560]')}>{p.name}</span>
                          <span className="text-muted-foreground">{p.civ}</span>
                          {p.resigned && <Chip tone="bad">resigned</Chip>}
                        </span>
                      ))}
                    </td>
                    <td className={NUM_CELL}>
                      {s.duration === undefined ? '—' : clockText(s.duration)}
                    </td>
                    <td className={NUM_CELL}>{compact(g.ops)}</td>
                  </tr>
                  {isOpen && (
                    <tr>
                      <td colSpan={4} className="px-0 py-4">
                        <BoardGrid>
                          <GameBoards game={open} />
                        </BoardGrid>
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

/** Where each machine's reader looked and what it found, and what is kept. */
function ReaderBoard({
  machines,
  storage,
  kept,
}: {
  machines: AoeMachine[]
  storage: { table: string; bytes: number; rows: number }[]
  kept: number
}) {
  if (machines.length === 0) return null
  const total = storage.reduce((n, s) => n + s.bytes, 0)
  return (
    <Board title="Readers" span={12} aside={`${bytes(total)} kept · newest ${String(kept)} games`}>
      {machines.map((m) => (
        <Facts
          key={m.id}
          list
          rows={[
            { k: 'Machine', v: m.name },
            {
              k: 'Recordings folder',
              v:
                m.dirs.length > 0 ? (
                  <span className={MONO}>{m.dirs.join(' · ')}</span>
                ) : (
                  <span className="text-muted-foreground">
                    none found under {m.looked.join(', ') || 'any known folder'}
                  </span>
                ),
            },
            { k: 'Recordings there', v: m.recordings },
            ...(m.error === null ? [] : [{ k: 'Error', v: m.error }]),
            ...(m.dropped === 0 ? [] : [{ k: 'Frames dropped', v: m.dropped }]),
          ]}
        />
      ))}
      <p className={FOOT}>
        The game writes one recording per game into its savegame folder; the agent finds that folder
        by looking, follows the newest file while it grows, and sends every operation in it. Nothing
        is thinned: each game is kept whole.
      </p>
    </Board>
  )
}
