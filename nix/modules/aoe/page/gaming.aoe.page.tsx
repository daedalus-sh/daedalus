import { When } from '@daedalus/ui/components/ago'
import { NUM_CELL } from '@daedalus/ui/components/modules/parts'
import { usePoll } from '@daedalus/ui/components/poll'
import { RowOpens } from '@daedalus/ui/components/row-opens'
import { ScreenBoard } from '@daedalus/ui/components/screen-board'
import { ServiceHead } from '@daedalus/ui/components/service-head'
import {
  CELL_NAME,
  CELL_SUB,
  TABLE,
  TABLE_HEAD,
  TABLE_ROW_DENSE,
  TableMore,
} from '@daedalus/ui/components/table'
import { CAPTION, FOOT, MONO } from '@daedalus/ui/components/tokens'
import { Board, BoardGrid, Chip, Facts, type Tone } from '@daedalus/ui/components/viz'
import { cn } from '@daedalus/ui/lib/cn'
import { ago, bytes, compact } from '@daedalus/ui/lib/format'
import { Fragment, useState } from 'react'
import { clockText } from './analysis'
import { GameBoards } from './game'
import type { Data } from './gaming.aoe.data'
import type { AoeGame, AoeListItem, AoeMachine } from './read'
import { fetchAoeGameFn, fetchAoeGamesFn, fetchAoeLiveFn } from './server'

/**
 * Age of Empires II: Definitive Edition, as the machines' agents read it
 * from the recording the game writes while a game is played
 * (../machine/). During a game the page leads with the picture of
 * the screen and the game so far; otherwise with the kept games, each opened
 * in place. It reads the live half every three seconds — the game is a slow
 * one, and its recording grows every few — and the list every fifteen.
 */
export default function AoeView({ data }: { data: Data }) {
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
          Nothing has been played yet. A computer that has Daedalus looks for the game's recordings
          by itself, and this page fills when it finds them.
        </p>
      )}
      <BoardGrid>
        {m !== null && <ScreenBoard m={m} integration="aoe" alt="The Age of Empires game window" />}
        {live.game !== null && <GameBoards game={live.game} />}
        <GamesBoard games={games.games} playing={live.game?.key ?? null} />
        <ReaderBoard machines={live.machines} storage={games.storage} />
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
            ? { label: `in a game, ${clockText(game.analysis.clock)}`, tone: 'ok' }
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

/** On a phone the players stand under the map. */
const WIDE = '@max-[40rem]/board:hidden'

function Who({ players }: { players: NonNullable<AoeListItem['summary']['players']> }) {
  return players.map((p) => (
    <span key={p.number} className="mr-4 inline-flex items-baseline gap-1.5">
      <span className={cn(p.me && 'font-semibold')}>{p.name === '' ? 'Computer' : p.name}</span>
      <span className="text-muted-foreground">{p.civ}</span>
      {p.resigned && <span className="text-muted-foreground">Resigned</span>}
    </span>
  ))
}

/** Games drawn before one asks for all. */
const FIRST = 10

function GamesBoard({ games, playing }: { games: AoeListItem[]; playing: string | null }) {
  const [open, setOpen] = useState<AoeGame | null>(null)
  const [all, setAll] = useState(false)
  const [loading, setLoading] = useState<string | null>(null)
  const [gone, setGone] = useState<string | null>(null)
  const toggle = async (key: string) => {
    if (open?.key === key) {
      setOpen(null)
      return
    }
    if (loading === key) return
    setLoading(key)
    setGone(null)
    try {
      const game = await fetchAoeGameFn({ data: { key } })
      setOpen(game)
      if (game === null) setGone(key)
    } catch {
      setGone(key)
    } finally {
      setLoading(null)
    }
  }
  return (
    <Board title="Games" span={12} aside={`${String(games.length)} kept`}>
      {games.length === 0 ? (
        <p className={CAPTION}>
          No game yet. The newest twenty recordings on your computer arrive first, then each game as
          it is played.
        </p>
      ) : (
        <table className={TABLE}>
          <thead>
            <tr className={TABLE_HEAD}>
              <th className="text-left">Game</th>
              <th className={cn('text-left', WIDE)}>Players</th>
              <th className={NUM_CELL}>Length</th>
              <th className={cn(NUM_CELL, WIDE)}>Commands</th>
              <th className="w-8" />
            </tr>
          </thead>
          <tbody>
            {(all ? games : games.slice(0, FIRST)).map((g) => {
              const s = g.summary
              const isOpen = open?.key === g.key
              return (
                <Fragment key={g.key}>
                  <tr
                    className={cn(TABLE_ROW_DENSE, 'cursor-pointer', isOpen && 'bg-raised')}
                    onClick={() => void toggle(g.key)}
                  >
                    <td>
                      <span className={`${CELL_NAME} flex items-center gap-1.5`}>
                        {s.map ?? 'Unknown map'}
                        {g.key === playing && <Chip tone="accent">Playing now</Chip>}
                        {s.ranked === true && <Chip>Ranked</Chip>}
                        {s.ended === false && g.key !== playing && <Chip>No ending kept</Chip>}
                      </span>
                      <span className={CELL_SUB}>
                        {g.startedAt === null ? 'Start not known' : <When at={g.startedAt} />}
                      </span>
                      <span className="mt-1 hidden @max-[40rem]/board:block">
                        <Who players={s.players ?? []} />
                      </span>
                    </td>
                    <td className={WIDE}>
                      <Who players={s.players ?? []} />
                    </td>
                    <td className={NUM_CELL}>
                      {s.duration === undefined ? '' : clockText(s.duration)}
                    </td>
                    <td className={cn(NUM_CELL, WIDE)}>{compact(g.ops)}</td>
                    <td className="text-right">
                      <RowOpens
                        open={isOpen}
                        busy={loading === g.key}
                        label={`The game on ${s.map ?? 'an unknown map'}`}
                      />
                    </td>
                  </tr>
                  {gone === g.key && (
                    <tr>
                      <td colSpan={5} className="pb-3 text-muted-foreground text-ui" role="status">
                        This game could not be read now.
                      </td>
                    </tr>
                  )}
                  {isOpen && (
                    <tr>
                      <td colSpan={5} className="px-0 py-4">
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
      {games.length > FIRST && (
        <ul className="m-0 list-none p-0">
          <TableMore
            open={all}
            onToggle={() => setAll(!all)}
            more={`${String(games.length - FIRST)} older`}
            less="Fewer"
          />
        </ul>
      )}
    </Board>
  )
}

/** Where each machine's reader looked and what it found, and what is kept. */
function ReaderBoard({
  machines,
  storage,
}: {
  machines: AoeMachine[]
  storage: { table: string; bytes: number; rows: number }[]
}) {
  if (machines.length === 0) return null
  const total = storage.reduce((n, s) => n + s.bytes, 0)
  return (
    <Board title="Readers" span={12} aside={`${bytes(total)} kept`}>
      {machines.map((m) => (
        <section key={m.id} className="mb-5 last-of-type:mb-0">
          <h3 className="m-0 mb-2.5 font-semibold text-body">{m.name}</h3>
          <Facts
            list
            rows={[
              {
                k: 'Recordings folder',
                v:
                  m.dirs.length > 0 ? (
                    <span className="flex min-w-0 flex-col gap-1">
                      {m.dirs.map((d) => (
                        <span key={d} className={`${MONO} text-balance`}>
                          {d}
                        </span>
                      ))}
                    </span>
                  ) : (
                    <span className="text-muted-foreground">
                      None found under {m.looked.join(', ') || 'any known folder'}
                    </span>
                  ),
              },
              { k: 'Recordings there', v: m.recordings },
              ...(m.error === null ? [] : [{ k: 'Error', v: m.error }]),
              ...(m.dropped === 0 ? [] : [{ k: 'Frames dropped', v: m.dropped }]),
            ]}
          />
        </section>
      ))}
      <p className={FOOT}>
        The game writes one recording per game into its savegame folder; the agent finds that folder
        by looking, follows the newest file while it grows, and sends every operation in it. Nothing
        is thinned: each game is kept whole.
      </p>
    </Board>
  )
}
