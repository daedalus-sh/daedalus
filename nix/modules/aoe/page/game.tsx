import { NUM_CELL } from '@daedalus/ui/components/modules/parts'
import {
  CELL_NAME,
  CELL_SUB,
  TABLE,
  TABLE_HEAD,
  TABLE_ROW_DENSE,
} from '@daedalus/ui/components/table'
import {
  CAPTION,
  FOOT,
  SEGMENT_ITEM,
  SEGMENT_ITEM_ON,
  SEGMENT_TRACK,
} from '@daedalus/ui/components/tokens'
import { BarList, Board, Chip, Measures } from '@daedalus/ui/components/viz'
import { cn } from '@daedalus/ui/lib/cn'
import { compact } from '@daedalus/ui/lib/format'
import { useState } from 'react'
import { type AgeName, clockText, type PlayerLine } from './analysis'
import { Dot, EconomyBoard, MapBoard } from './charts'
import { UnnamedBoard } from './names'
import type { AoeGame } from './read'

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

/** A player the game itself plays has no name. */
const named = (game: AoeGame): AoeGame => ({
  ...game,
  analysis: {
    ...game.analysis,
    players: game.analysis.players.map((p) => (p.name === '' ? { ...p, name: 'Computer' } : p)),
  },
})

export function GameBoards({ game: read }: { game: AoeGame }) {
  const game = named(read)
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
        <Board title="Units queued" span={6} aside={`By ${shown.name}, as asked for`}>
          <BarList
            items={shown.queued.slice(0, 12).map((u) => ({ label: u.name, value: u.count }))}
            empty="Nothing queued yet"
          />
        </Board>
      )}
      <OwnBoard game={game} />
      <TimelineBoard game={game} />
      <UnnamedBoard game={game} />
    </>
  )
}

/** Where it is narrow, a player's figures stand under the name, each with its own. */
const ROOMY = '@max-[46rem]/board:hidden'
const NARROW = '@min-[46rem]/board:hidden'

/** The same figures in words. */
function figures(p: PlayerLine): string[] {
  const ages = AGE_ORDER.flatMap((age) => {
    const mark = p.ages[age]
    if (mark?.reached !== undefined) return [`${AGE_LABEL[age]} at ${clockText(mark.reached)}`]
    return mark?.clicked === undefined ? [] : [`${AGE_LABEL[age]} on the way`]
  })
  return [
    ages.join(', '),
    `${String(p.villagersQueued)} villagers and ${String(p.militaryQueued)} military queued`,
    p.state === null
      ? ''
      : `${compact(p.state.resources)} in stock, ${String(p.state.objects)} objects`,
    `${String(p.apm)} actions a minute`,
  ].filter((l) => l !== '')
}

function PlayersBoard({ game }: { game: AoeGame }) {
  const a = game.analysis
  return (
    <Board
      title="Players"
      span={12}
      aside={`${game.summary.map}, ${clockText(a.clock)}${a.ended ? ', over' : ''}`}
    >
      <table className={TABLE}>
        <thead>
          <tr className={TABLE_HEAD}>
            <th className="text-left">Player</th>
            <th className="text-left @max-[46rem]/board:text-right">Age</th>
            {AGE_ORDER.map((age) => (
              <th key={age} className={cn(NUM_CELL, ROOMY)}>
                {AGE_LABEL[age]}
              </th>
            ))}
            <th className={cn(NUM_CELL, ROOMY)}>Villagers queued</th>
            <th className={cn(NUM_CELL, ROOMY)}>Military queued</th>
            <th className={cn(NUM_CELL, ROOMY)}>Stockpile</th>
            <th className={cn(NUM_CELL, ROOMY)}>Objects</th>
            <th className={cn(NUM_CELL, ROOMY)}>APM</th>
          </tr>
        </thead>
        <tbody>
          {a.players.map((p) => (
            <tr key={p.number} className={TABLE_ROW_DENSE}>
              <td>
                {/* Over the figures the colour stays beside the name. */}
                <span className="flex items-center gap-2 @max-[46rem]/board:items-baseline">
                  <Dot p={p} />
                  <span>
                    <span className={`${CELL_NAME} flex flex-wrap items-center gap-x-1.5 gap-y-1`}>
                      {p.name}
                      {p.me && <Chip>You</Chip>}
                      {p.resignedAt !== undefined && (
                        <Chip tone="bad">Resigned at {clockText(p.resignedAt)}</Chip>
                      )}
                    </span>
                    <span className={CELL_SUB}>{p.civ}</span>
                    {figures(p).map((l) => (
                      <span key={l} className={cn('block text-muted-foreground text-note', NARROW)}>
                        {l}
                      </span>
                    ))}
                  </span>
                </span>
              </td>
              <td className="@max-[46rem]/board:text-right">{ageNow(p)}</td>
              {AGE_ORDER.map((age) => {
                const mark = p.ages[age]
                return (
                  <td
                    key={age}
                    className={cn(NUM_CELL, ROOMY)}
                    title={
                      mark?.clicked === undefined ? undefined : `clicked ${clockText(mark.clicked)}`
                    }
                  >
                    {mark?.reached !== undefined ? (
                      clockText(mark.reached)
                    ) : mark?.clicked !== undefined ? (
                      <span className="text-muted-foreground">On the way</span>
                    ) : (
                      '—'
                    )}
                  </td>
                )
              })}
              <td className={cn(NUM_CELL, ROOMY)}>{p.villagersQueued}</td>
              <td className={cn(NUM_CELL, ROOMY)}>{p.militaryQueued}</td>
              <td className={cn(NUM_CELL, ROOMY)}>
                {p.state === null ? '—' : compact(p.state.resources)}
              </td>
              <td className={cn(NUM_CELL, ROOMY)}>{p.state?.objects ?? '—'}</td>
              <td className={cn(NUM_CELL, ROOMY)}>{p.apm}</td>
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
        <li key={`${String(l.t)} ${l.text}`} className="flex items-baseline gap-3 text-ui">
          <span className="w-12 flex-none tabular-nums text-muted-foreground">
            {clockText(l.t)}
          </span>
          <span className={cn(l.kind === 'research' && 'text-subdued')}>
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
    <Board title={`What ${me.name} got done`} span={6} aside="The game's own notices">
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
            empty="None yet"
          />
        </div>
        <div>
          <p className={CAPTION}>Buildings finished</p>
          <BarList
            items={own.built.slice(0, 10).map((c) => ({ label: strip(c.text), value: c.count }))}
            empty="None yet"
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
    <Board
      title="What happened"
      span={6}
      aside={`${String(rows.length)} ${rows.length === 1 ? 'moment' : 'moments'}`}
    >
      <ol className="m-0 flex max-h-[26rem] list-none flex-col gap-1 overflow-y-auto p-0">
        {rows.map((r, n) => {
          const who = r.p === undefined ? undefined : players.get(r.p)
          return (
            // biome-ignore lint/suspicious/noArrayIndexKey: two moments can share a clock and a text
            <li key={n} className="flex items-baseline gap-3 text-ui">
              <span className="w-12 flex-none tabular-nums text-muted-foreground">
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
