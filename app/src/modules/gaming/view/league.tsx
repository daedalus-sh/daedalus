import { useState } from 'react'
import { Ago } from '../../../components/ago'
import { NUM_CELL, QuietState } from '../../../components/modules/parts'
import { usePoll } from '../../../components/poll'
import {
  CELL_NAME,
  CELL_QUIET,
  CELL_SUB,
  TABLE,
  TABLE_HEAD,
  TABLE_ROW_DENSE,
} from '../../../components/table'
import { CAPTION, FOOT, MONO } from '../../../components/tokens'
import { Board, BoardGrid, Chip, Facts, Stat, StatStrip } from '../../../components/viz'
import type { LeagueMachine } from '../../../core/league/read'
import { compact, duration, num } from '../../../lib/format'
import type { LiveSummary, LiveTeam } from '../../../lib/league/summary'
import { fetchLeagueGamesFn, fetchLeagueLiveFn } from '../../../server/league'
import type { GamingData } from '../data'
import { ChampSelectBoard, ProfileBoard } from './league-champ'
import { GamesBoard } from './league-games'
import { RawBoard, StorageBoard } from './league-raw'

/**
 * League of Legends, as the machines' agents read it on loopback — the
 * client's API and, during a game, the game's own (agent/src/node/league/).
 * Everything the agent pushes is kept (core/league/): the live picture here,
 * a second by second record of the last few games, and every game's record
 * the client's match history holds. The page reads the live half every
 * second while it is open.
 */
export function LeagueView({ data }: { data: Extract<GamingData, { tab: 'league' }> }) {
  const [live, setLive] = useState(data.live)
  const [games, setGames] = useState({ games: data.games, storage: data.storage })
  usePoll(
    async () => {
      setLive(await fetchLeagueLiveFn())
    },
    1000,
    true,
  )
  usePoll(
    async () => {
      setGames(await fetchLeagueGamesFn())
    },
    15_000,
    true,
  )

  const m = live.machines[0]
  if (m === undefined) {
    return (
      <QuietState>
        No machine has reported League of Legends yet. The agent reads it on any Windows or macOS
        machine where the client runs, from agent 0.33 on; open the client there and this page fills
        within seconds.
      </QuietState>
    )
  }
  const phase = m.client?.phase ?? null

  return (
    <>
      <StatusStrip m={m} />
      <BoardGrid>
        {phase === 'ChampSelect' && m.bodies.champSelect !== undefined && (
          <ChampSelectBoard body={m.bodies.champSelect} champions={m.champions} />
        )}
        {m.live !== null && <LiveBoards live={m.live} at={m.liveAt} />}
        <ProfileBoard m={m} />
        <GamesBoard games={games.games} />
        <RawBoard m={m} />
        <StorageBoard storage={games.storage} policy={live.policy} />
      </BoardGrid>
    </>
  )
}

const PHASE: Record<string, string> = {
  None: 'In the client',
  Lobby: 'In a lobby',
  Matchmaking: 'Looking for a match',
  ReadyCheck: 'Match found',
  ChampSelect: 'Champion select',
  GameStart: 'Loading',
  InProgress: 'In game',
  Reconnect: 'Reconnecting',
  WaitingForStats: 'Waiting for stats',
  PreEndOfGame: 'Game over',
  EndOfGame: 'Game over',
}

function StatusStrip({ m }: { m: LeagueMachine }) {
  const c = m.client
  const errors = Object.entries(c?.errors ?? {})
  return (
    <StatStrip>
      <Stat
        label="Machine"
        value={m.name}
        sub={c === null ? 'never seen the client' : <Ago at={c.at} />}
      />
      <Stat
        label="Client"
        value={c?.running ? 'running' : 'closed'}
        tone={c?.running ? 'ok' : 'muted'}
        sub={c?.install ?? undefined}
      />
      <Stat
        label="Phase"
        value={c?.phase === null || c === null ? '—' : (PHASE[c.phase] ?? c.phase)}
      />
      <Stat
        label="Game clock"
        value={m.live === null ? '—' : duration(Math.floor(m.live.gameTime))}
        sub={m.liveAt === null ? 'no game running' : <Ago at={m.liveAt} />}
      />
      <Stat
        label="Reads"
        value={errors.length === 0 ? 'clean' : `${String(errors.length)} failing`}
        tone={errors.length === 0 ? 'ok' : 'warn'}
        title={errors.map(([k, v]) => `${k}: ${v}`).join('\n')}
        sub={c?.tls === null || c === null ? undefined : `TLS ${c.tls}`}
      />
    </StatStrip>
  )
}

function LiveBoards({ live, at }: { live: LiveSummary; at: string | null }) {
  const teams = Object.entries(live.teams)
  const mine = live.me.team
  const order = teams.sort(([a], [b]) => Number(b === mine) - Number(a === mine))
  const [a, b] = order
  const diff = a !== undefined && b !== undefined ? a[1].itemGold - b[1].itemGold : null
  return (
    <>
      <Board
        title={`Live game · ${live.mode ?? ''} · ${duration(Math.floor(live.gameTime))}`}
        span={12}
        aside={at === null ? undefined : <Ago at={at} />}
      >
        <StatStrip>
          {order.map(([team, t]) => (
            <Stat
              key={team}
              label={team === mine ? 'Your team' : 'Enemy team'}
              value={`${String(t.kills)} kills`}
              sub={`items worth ${compact(t.itemGold)} gold`}
            />
          ))}
          {diff !== null && (
            <Stat
              label="Item value lead"
              value={`${diff >= 0 ? '+' : ''}${compact(diff)}`}
              tone={diff >= 0 ? 'ok' : 'warn'}
              sub="your team minus theirs"
            />
          )}
          <Stat label="Your gold" value={num(live.me.gold)} sub={`level ${num(live.me.level)}`} />
        </StatStrip>
        {order.map(([team, t]) => (
          <TeamTable key={team} team={team} t={t} mine={team === mine} me={live.me.riotId} />
        ))}
        <p className={FOOT}>
          Item value is what the items each player holds cost, as the game prices them: the closest
          thing to a team&apos;s gold the game shows about the other side. Nothing here is hidden
          from you in the game itself.
        </p>
      </Board>
      <MyStatsBoard live={live} />
      <EventsBoard live={live} />
    </>
  )
}

function TeamTable({
  team,
  t,
  mine,
  me,
}: {
  team: string
  t: LiveTeam
  mine: boolean
  me: string | null
}) {
  return (
    <table className={TABLE}>
      <thead>
        <tr className={TABLE_HEAD}>
          <th className="text-left">
            {mine ? 'Your team' : 'Enemy team'} · {team}
          </th>
          <th className={NUM_CELL}>Lvl</th>
          <th className={NUM_CELL}>K / D / A</th>
          <th className={NUM_CELL}>CS</th>
          <th className={NUM_CELL}>Wards</th>
          <th className="text-left">Items</th>
          <th className={NUM_CELL}>Value</th>
        </tr>
      </thead>
      <tbody>
        {t.players.map((p) => (
          <tr key={p.riotId} className={TABLE_ROW_DENSE}>
            <td>
              <p className={CELL_NAME}>
                {p.champion} {p.riotId === me && <Chip tone="accent">you</Chip>}{' '}
                {p.isDead && <Chip tone="bad">dead {num(p.respawn)}s</Chip>}
              </p>
              <p className={CELL_SUB}>
                {p.riotId} · {p.position ?? '—'} · {p.spells.join(' + ')}
                {p.keystone !== null && ` · ${p.keystone}`}
              </p>
            </td>
            <td className={NUM_CELL}>{num(p.level)}</td>
            <td className={NUM_CELL}>
              {p.kills} / {p.deaths} / {p.assists}
            </td>
            <td className={NUM_CELL}>{p.cs}</td>
            <td className={NUM_CELL}>{num(p.wardScore, 1)}</td>
            <td className={CELL_QUIET}>
              {p.items
                .map((i) => i.name)
                .filter(Boolean)
                .join(', ') || '—'}
            </td>
            <td className={NUM_CELL}>{compact(p.itemGold)}</td>
          </tr>
        ))}
      </tbody>
    </table>
  )
}

/** The active player's champion stats, as the game reports them. */
function MyStatsBoard({ live }: { live: LiveSummary }) {
  const rows = Object.entries(live.me.stats)
    .filter(([, v]) => typeof v === 'number' || typeof v === 'string')
    .map(([k, v]) => ({
      k: k.replace(/([A-Z])/g, ' $1').toLowerCase(),
      v: typeof v === 'number' ? num(v, 2) : String(v),
    }))
  return (
    <Board title="Your champion" span={6}>
      {rows.length === 0 ? (
        <p className={CAPTION}>The game reports no stats (spectating?).</p>
      ) : (
        <Facts rows={rows} />
      )}
    </Board>
  )
}

function EventsBoard({ live }: { live: LiveSummary }) {
  const events = [...live.events].reverse().slice(0, 40)
  return (
    <Board title="Events" span={6} aside={`${String(live.events.length)} so far`}>
      <table className={TABLE}>
        <tbody>
          {events.map((e) => (
            <tr key={e.id} className={TABLE_ROW_DENSE}>
              <td className={`${CELL_QUIET} w-16`}>{duration(Math.floor(e.time))}</td>
              <td>
                <p className={CELL_NAME}>{e.name}</p>
                <p className={`${CELL_SUB} ${MONO}`}>
                  {Object.entries(e.detail)
                    .map(([k, v]) => `${k}: ${Array.isArray(v) ? v.join(', ') : String(v)}`)
                    .join(' · ')}
                </p>
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </Board>
  )
}
