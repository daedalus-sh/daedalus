import { NUM_CELL } from '@daedalus/ui/components/modules/parts'
import {
  CELL_NAME,
  CELL_SUB,
  TABLE,
  TABLE_HEAD,
  TABLE_ROW_DENSE,
} from '@daedalus/ui/components/table'
import { CAPTION, SUB } from '@daedalus/ui/components/tokens'
import { Chip, Measures, Trend } from '@daedalus/ui/components/viz'
import { cn } from '@daedalus/ui/lib/cn'
import { compact, duration, num } from '@daedalus/ui/lib/format'
import type { BoardTeam } from './board'
import { ChampIcon, Items, KdaCell } from './parts'
import { JsonFold } from './raw'
import type { GameDetail } from './read'

// One game, opened in place under its row: the final scoreboard out of the
// match history's record, the game second by second when the agent kept it,
// and what Riot sent, folded.

/** Where it is narrow, a player's other figures stand under the name. */
const ROOMY = '@max-[40rem]/game:hidden'
const NARROW = '@min-[40rem]/game:hidden'

export function GameView({ g }: { g: GameDetail }) {
  const board = g.board
  return (
    <div className="@container/game -mx-3 flex flex-col gap-3 rounded-lg bg-raised p-3">
      {board === null ? (
        <p className={CAPTION}>The client has not sent this game&apos;s record yet.</p>
      ) : (
        board.teams.map((t, i) => (
          <TeamBoard key={t.teamId} t={t} first={i === 0} patch={board.patch} />
        ))
      )}
      <Series g={g} />
      <div className="-mx-2.5 flex flex-wrap gap-x-1">
        <JsonFold label="Match record" value={g.bodies.detail} />
        <JsonFold label="Timeline" value={g.bodies.timeline} />
        <JsonFold label="End-of-game stats" value={g.bodies.eog} />
        <JsonFold label="Champion select" value={g.bodies.champSelect} />
        <JsonFold label="Last live read" value={g.bodies.live} />
      </div>
    </div>
  )
}

function TeamBoard({ t, first, patch }: { t: BoardTeam; first: boolean; patch: string | null }) {
  const objectives = [
    t.towers === null ? null : `${String(t.towers)} towers`,
    t.dragons === null ? null : `${String(t.dragons)} dragons`,
    t.barons === null ? null : `${String(t.barons)} barons`,
  ].filter((x) => x !== null)
  return (
    <table className={TABLE}>
      <thead>
        <tr className={TABLE_HEAD}>
          <th className="py-1.5 text-left">
            <span className="flex flex-wrap items-center gap-x-2">
              {first ? 'Your team' : 'Enemy team'}
              {t.win !== null && (
                <Chip tone={t.win ? 'info' : 'bad'}>{t.win ? 'Victory' : 'Defeat'}</Chip>
              )}
              <span className="font-normal normal-case">
                {String(t.kills)} kills, {compact(t.gold)} gold
                {objectives.length > 0 && `, ${objectives.join(', ')}`}
              </span>
            </span>
          </th>
          <th className={NUM_CELL}>K / D / A</th>
          <th className={cn(NUM_CELL, ROOMY)}>CS</th>
          <th className={cn(NUM_CELL, ROOMY)}>Damage</th>
          <th className={cn(NUM_CELL, ROOMY)}>Gold</th>
          <th className={cn('pl-5 text-left', ROOMY)}>Items</th>
        </tr>
      </thead>
      <tbody>
        {t.players.map((p) => (
          <tr key={p.name} className={cn(TABLE_ROW_DENSE, p.me && 'bg-raised')}>
            <td>
              <span className="flex items-center gap-2.5">
                <span className="relative">
                  <ChampIcon id={p.championId} name={null} size={28} />
                  {p.level !== null && (
                    <span className="absolute -right-1 -bottom-1 rounded-full bg-background px-1 text-axis tabular-nums ring-1 ring-hairline">
                      {p.level}
                    </span>
                  )}
                </span>
                <span className="min-w-0">
                  <span className={`${CELL_NAME} flex items-center gap-1.5`}>
                    {p.name.split('#')[0]}
                    {p.me && <Chip tone="accent">You</Chip>}
                  </span>
                  <span className={cn(CELL_SUB, ROOMY)}>{num(p.vision)} vision</span>
                  <span className={cn(CELL_SUB, NARROW, 'whitespace-normal text-balance')}>
                    {num(p.cs)} CS, {compact(p.damage)} damage, {compact(p.gold)} gold,{' '}
                    {num(p.vision)} vision
                  </span>
                  <span className={cn('mt-1 block', NARROW)}>
                    <Items ids={p.items} patch={patch} />
                  </span>
                </span>
              </span>
            </td>
            <td className={NUM_CELL}>
              <KdaCell k={p.kills} d={p.deaths} a={p.assists} />
            </td>
            <td className={cn(NUM_CELL, ROOMY)}>{num(p.cs)}</td>
            <td className={cn(NUM_CELL, ROOMY)}>{compact(p.damage)}</td>
            <td className={cn(NUM_CELL, ROOMY)}>{compact(p.gold)}</td>
            <td className={cn('pl-5', ROOMY)}>
              <Items ids={p.items} patch={patch} />
            </td>
          </tr>
        ))}
      </tbody>
    </table>
  )
}

/** The game as the agent read it every second — only the last few games keep it. */
function Series({ g }: { g: GameDetail }) {
  const series = g.series
  const last = series.at(-1)
  if (series.length < 2 || last === undefined) return null
  const mine = g.final?.me.team ?? null
  const teams = Object.keys(last.teams)
  const ours = teams.find((t) => t === mine) ?? teams[0]
  const theirs = teams.find((t) => t !== ours)
  const lead = series.map(
    (p) =>
      (ours === undefined ? 0 : (p.teams[ours]?.itemGold ?? 0)) -
      (theirs === undefined ? 0 : (p.teams[theirs]?.itemGold ?? 0)),
  )
  const finalLead = lead.at(-1) ?? 0
  const said = (v: number, i: number) => `${duration(Math.floor(series[i]?.t ?? 0))}: ${num(v)}`
  return (
    <div className="flex flex-col gap-1">
      <Measures
        items={[
          {
            k: 'Item lead at the end',
            v: `${finalLead >= 0 ? '+' : ''}${compact(finalLead)}`,
            tone: finalLead >= 0 ? 'ok' : 'warn',
          },
          { k: 'Biggest lead', v: compact(Math.max(0, ...lead)) },
          { k: 'Biggest deficit', v: compact(Math.max(0, ...lead.map((x) => -x))) },
          { k: 'Read', v: `${num(series.length)} times over ${duration(Math.floor(last.t))}` },
        ]}
      />
      <div className="grid gap-x-6 min-[56rem]:grid-cols-2">
        <div>
          <p className={SUB}>Your team&apos;s item value</p>
          <Trend
            values={series.map((p) => (ours === undefined ? 0 : (p.teams[ours]?.itemGold ?? 0)))}
            tone="ok"
            height={70}
            say={said}
          />
        </div>
        <div>
          <p className={SUB}>The enemy team&apos;s item value</p>
          <Trend
            values={series.map((p) =>
              theirs === undefined ? 0 : (p.teams[theirs]?.itemGold ?? 0),
            )}
            tone="warn"
            height={70}
            say={said}
          />
        </div>
        <div>
          <p className={SUB}>Your CS</p>
          <Trend values={series.map((p) => p.me.cs ?? 0)} tone="accent" height={70} say={said} />
        </div>
        <div>
          <p className={SUB}>Your unspent gold</p>
          <Trend values={series.map((p) => p.me.gold ?? 0)} height={70} say={said} />
        </div>
      </div>
    </div>
  )
}
