import { useState } from 'react'
import { NUM_CELL } from '../../../components/modules/parts'
import { CELL_NAME, CELL_SUB, TABLE, TABLE_HEAD, TABLE_ROW_DENSE } from '../../../components/table'
import {
  CAPTION,
  FOOT,
  SEGMENT_ITEM,
  SEGMENT_ITEM_ON,
  SEGMENT_TRACK,
} from '../../../components/tokens'
import { BarList, Board, Chip, Measures } from '../../../components/viz'
import type { AoeGame } from '../../../core/aoe/read'
import { type AgeName, clockText, type PlayerLine } from '../../../lib/aoe/analysis'
import { cn } from '../../../lib/cn'
import { compact } from '../../../lib/format'
import { Dot, EconomyBoard, MapBoard } from './aoe-charts'
import { UnnamedBoard } from './aoe-names'

// One Age of Empires game as the recording tells it: who is ahead and since
// when, what each player asked for, where they built, and what the game told
// the recording player. The same boards serve the game being played and one
// opened from the list.
//
// A recording holds commands, not outcomes, and every board says which it
// shows: "queued" and "placed" are clicks; the stockpile and the object
// count are the game's own figures.

const AGE_LABEL: Record<AgeName, string> = {
  feudal: 'Feudal',
  castle: 'Castle',
  imperial: 'Imperial',
}
const AGE_ORDER: AgeName[] = ['feudal', 'castle', 'imperial']

function ageNow(p: PlayerLine): string {
  const reached = [...AGE_ORDER].reverse().find((a) => p.ages[a]?.reached !== undefined)
  return reached === undefined ? 'Dark' : AGE_LABEL[reached]
}

export function GameBoards({ game }: { game: AoeGame }) {
  const a = game.analysis
  const [who, setWho] = useState(game.lobby.owner)
  const shown = a.players.find((p) => p.number === who) ?? a.players[0]
  return (
    <>
      <PlayersBoard game={game} />
      <EconomyBoard game={game} />
      <MapBoard game={game} />
      {shown !== undefined && (
        <Board
          title="Build order"
          span={6}
          aside={
            <span className={SEGMENT_TRACK}>
              {a.players.map((p) => (
                <button
                  key={p.number}
                  type="button"
                  className={cn(SEGMENT_ITEM, p.number === shown.number && SEGMENT_ITEM_ON)}
                  onClick={() => setWho(p.number)}
                >
                  {p.name}
                </button>
              ))}
            </span>
          }
        >
          <BuildOrder game={game} p={shown} />
        </Board>
      )}
      {shown !== undefined && (
        <Board title="Units queued" span={6} aside={`${shown.name} · clicks, not units made`}>
          <BarList
            items={shown.queued.slice(0, 12).map((u) => ({ label: u.name, value: u.count }))}
            empty="nothing queued yet"
          />
        </Board>
      )}
      <OwnBoard game={game} />
      <TimelineBoard game={game} />
      <UnnamedBoard game={game} />
    </>
  )
}

function PlayersBoard({ game }: { game: AoeGame }) {
  const a = game.analysis
  return (
    <Board
      title="Players"
      span={12}
      aside={`${game.summary.map} · ${clockText(a.clock)}${a.ended ? ' · over' : ''}`}
    >
      <table className={TABLE}>
        <thead>
          <tr className={TABLE_HEAD}>
            <th className="text-left">Player</th>
            <th className="text-left">Age</th>
            {AGE_ORDER.map((age) => (
              <th key={age} className={NUM_CELL}>
                {AGE_LABEL[age]}
              </th>
            ))}
            <th className={NUM_CELL}>Villagers queued</th>
            <th className={NUM_CELL}>Military queued</th>
            <th className={NUM_CELL}>Stockpile</th>
            <th className={NUM_CELL}>Objects</th>
            <th className={NUM_CELL}>APM</th>
          </tr>
        </thead>
        <tbody>
          {a.players.map((p) => (
            <tr key={p.number} className={TABLE_ROW_DENSE}>
              <td>
                <span className="flex items-center gap-2">
                  <Dot p={p} />
                  <span>
                    <span className={`${CELL_NAME} flex items-center gap-1.5`}>
                      {p.name}
                      {p.me && <Chip>recording</Chip>}
                      {p.resignedAt !== undefined && (
                        <Chip tone="bad">resigned {clockText(p.resignedAt)}</Chip>
                      )}
                    </span>
                    <span className={CELL_SUB}>{p.civ}</span>
                  </span>
                </span>
              </td>
              <td>{ageNow(p)}</td>
              {AGE_ORDER.map((age) => {
                const mark = p.ages[age]
                return (
                  <td
                    key={age}
                    className={NUM_CELL}
                    title={
                      mark?.clicked === undefined ? undefined : `clicked ${clockText(mark.clicked)}`
                    }
                  >
                    {mark?.reached !== undefined ? (
                      clockText(mark.reached)
                    ) : mark?.clicked !== undefined ? (
                      <span className="text-muted-foreground">on the way</span>
                    ) : (
                      '—'
                    )}
                  </td>
                )
              })}
              <td className={NUM_CELL}>{p.villagersQueued}</td>
              <td className={NUM_CELL}>{p.militaryQueued}</td>
              <td className={NUM_CELL}>{p.state === null ? '—' : compact(p.state.resources)}</td>
              <td className={NUM_CELL}>{p.state?.objects ?? '—'}</td>
              <td className={NUM_CELL}>{p.apm}</td>
            </tr>
          ))}
        </tbody>
      </table>
      <p className={FOOT}>
        Ages are when the game announced them (hover for the click). Queued counts are commands: a
        unit queued may have been cancelled. Stockpile is food, wood, gold and stone held, added up;
        objects is everything the player owns, units and buildings. Both are the game's own figures,
        written into the recording every few seconds.
      </p>
    </Board>
  )
}

/** What the player asked for, in order: buildings, techs, the ages. */
function BuildOrder({ game, p }: { game: AoeGame; p: PlayerLine }) {
  const steps = [
    ...game.analysis.sites
      .filter((s) => s.p === p.number)
      .map((s) => ({ t: s.t, kind: 'build', text: s.name })),
    ...p.researched.map((r) => ({ t: r.t, kind: 'research', text: r.name })),
  ].sort((x, y) => x.t - y.t)
  // The same building back to back is one line with a count.
  const lines: { t: number; kind: string; text: string; n: number }[] = []
  for (const s of steps) {
    const last = lines.at(-1)
    if (last !== undefined && last.kind === s.kind && last.text === s.text) last.n++
    else lines.push({ ...s, n: 1 })
  }
  if (lines.length === 0) return <p className={CAPTION}>Nothing placed or researched yet.</p>
  return (
    <ol className="m-0 flex max-h-[26rem] list-none flex-col gap-1 overflow-y-auto p-0">
      {lines.map((l) => (
        <li key={`${String(l.t)} ${l.text}`} className="flex items-baseline gap-3 text-[0.82rem]">
          <span className="w-12 flex-none text-right tabular-nums text-muted-foreground">
            {clockText(l.t)}
          </span>
          <span className={cn(l.kind === 'research' && 'text-(--info)')}>
            {l.text}
            {l.n > 1 && <span className="text-muted-foreground"> × {l.n}</span>}
          </span>
        </li>
      ))}
    </ol>
  )
}

/** What the game told the recording player: the only outcomes a recording has. */
function OwnBoard({ game }: { game: AoeGame }) {
  const own = game.analysis.own
  const me = game.analysis.players.find((p) => p.me)
  if (me === undefined || own.created.length + own.built.length + own.completed.length === 0) {
    return null
  }
  const strip = (text: string) => text.replace(/ (Created|Built)$/i, '')
  return (
    <Board title={`What ${me.name} got done`} span={6} aside="the game's own notices">
      <Measures
        items={[
          { k: 'Villagers created', v: own.villagersCreated },
          {
            k: 'Villagers queued',
            v: me.villagersQueued,
          },
          { k: 'Techs finished', v: own.completed.length },
          {
            k: 'Attack warnings',
            v: own.attacks.length,
            tone: own.attacks.length > 0 ? 'warn' : undefined,
          },
        ]}
      />
      <div className="grid grid-cols-2 gap-5 max-[40rem]:grid-cols-1">
        <div>
          <p className={CAPTION}>Units created</p>
          <BarList
            items={own.created.slice(0, 10).map((c) => ({ label: strip(c.text), value: c.count }))}
            empty="none yet"
          />
        </div>
        <div>
          <p className={CAPTION}>Buildings finished</p>
          <BarList
            items={own.built.slice(0, 10).map((c) => ({ label: strip(c.text), value: c.count }))}
            empty="none yet"
          />
        </div>
      </div>
      <p className={FOOT}>
        The game writes its notices to the recording player into the recording ("Villager Created",
        "House Built"), so these are things that happened, not clicks. The opponent has no such
        notices: for them only the commands and the two figures above are known.
      </p>
    </Board>
  )
}

function TimelineBoard({ game }: { game: AoeGame }) {
  const a = game.analysis
  const players = new Map(a.players.map((p) => [p.number, p]))
  const rows = [
    ...a.events.map((e) => ({ t: e.t, p: e.p, text: e.text, chat: false })),
    ...a.chat.map((c) => ({ t: c.t, p: undefined, text: c.text, chat: true })),
  ].sort((x, y) => x.t - y.t)
  if (rows.length === 0) return null
  return (
    <Board title="What happened" span={6} aside={`${String(rows.length)} moments`}>
      <ol className="m-0 flex max-h-[26rem] list-none flex-col gap-1 overflow-y-auto p-0">
        {rows.map((r, n) => {
          const who = r.p === undefined ? undefined : players.get(r.p)
          return (
            // biome-ignore lint/suspicious/noArrayIndexKey: two moments can share a clock and a text
            <li key={n} className="flex items-baseline gap-3 text-[0.82rem]">
              <span className="w-12 flex-none text-right tabular-nums text-muted-foreground">
                {clockText(r.t)}
              </span>
              <span
                className={cn(
                  'min-w-0 [overflow-wrap:anywhere]',
                  r.chat && 'text-muted-foreground',
                )}
              >
                {who !== undefined && (
                  <span className="mr-1.5 inline-flex items-center gap-1.5">
                    <Dot p={who} />
                    {who.name}
                  </span>
                )}
                {r.text}
              </span>
            </li>
          )
        })}
      </ol>
    </Board>
  )
}
