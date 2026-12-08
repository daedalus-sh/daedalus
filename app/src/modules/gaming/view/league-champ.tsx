v: members.map(who).join(", ") || "—",import { NUM_CELL } from '../../../components/modules/parts'
import { CELL_NAME, CELL_SUB, TABLE, TABLE_HEAD, TABLE_ROW_DENSE } from '../../../components/table'
import { CAPTION } from '../../../components/tokens'
import { Board, Chip, Measures, Progress } from '../../../components/viz'
import type { LeagueMachine } from '../../../core/league/read'
import { num } from '../../../lib/format'
import { rankedQueues, title } from '../../../lib/league/board'
import { queueName } from '../../../lib/league/summary'
import { ChampIcon, ProfileIcon } from './league-parts'

// What the client says before a game: champion select, the queue, and the
// account. Riot's shapes, read defensively — a field that is not there is a
// dash.

type J = Record<string, unknown>
const o = (v: unknown): J =>
  typeof v === 'object' && v !== null && !Array.isArray(v) ? (v as J) : {}
const a = (v: unknown): unknown[] => (Array.isArray(v) ? v : [])
const n = (v: unknown): number | null => (typeof v === 'number' ? v : null)
const s = (v: unknown): string | null => (typeof v === 'string' && v !== '' ? v : null)

export function ChampSelectBoard({
  body,
  champions,
}: {
  body: unknown
  champions: Record<number, string>
}) {
  const b = o(body)
  const me = n(b.localPlayerCellId)
  const timer = o(b.timer)
  const bans = o(b.bans)
  const name = (id: number | null) =>
    id === null || id === 0 ? null : (champions[id] ?? `#${String(id)}`)
  const banRow = (v: unknown) => {
    const ids = a(v)
      .map(n)
      .filter((x): x is number => x !== null && x > 0)
    return ids.length === 0 ? (
      <span className="text-muted-foreground">none yet</span>
    ) : (
      <span className="inline-flex gap-1">
        {ids.map((id) => (
          <ChampIcon key={id} id={id} name={name(id)} size={24} dim />
        ))}
      </span>
    )
  }
  const left = Math.round((n(timer.adjustedTimeLeftInPhase) ?? 0) / 1000)
  return (
    <Board
      title="Champion select"
      span={12}
      aside={`${title(s(timer.phase) ?? '')} · ${num(left)}s left`}
    >
      <Measures
        items={[
          { k: 'Your bans', v: banRow(bans.myTeamBans) },
          { k: 'Their bans', v: banRow(bans.theirTeamBans) },
        ]}
      />
      <div className="grid gap-4 min-[56rem]:grid-cols-2">
        {(['myTeam', 'theirTeam'] as const).map((side) => (
          <table key={side} className={TABLE}>
            <thead>
              <tr className={TABLE_HEAD}>
                <th className="text-left">{side === 'myTeam' ? 'Your team' : 'Their team'}</th>
                <th className="text-left">Role</th>
              </tr>
            </thead>
            <tbody>
              {a(b[side]).map((x) => {
                const p = o(x)
                const picked = n(p.championId) ?? 0
                const hover = n(p.championPickIntent) ?? 0
                const shown = picked > 0 ? picked : hover
                return (
                  <tr key={String(p.cellId)} className={TABLE_ROW_DENSE}>
                    <td>
                      <span className="flex items-center gap-2.5">
                        <ChampIcon
                          id={shown > 0 ? shown : null}
                          name={name(shown)}
                          size={32}
                          dim={picked === 0}
                        />
                        <span>
                          <span className={`${CELL_NAME} flex items-center gap-1.5`}>
                            {name(shown) ?? 'Picking…'}
                            {picked === 0 && hover > 0 && <Chip>hovering</Chip>}
                            {n(p.cellId) === me && <Chip tone="accent">you</Chip>}
                          </span>
                          <span className={CELL_SUB}>
                            {s(p.gameName) ?? 'hidden by the client'}
                          </span>
                        </span>
                      </span>
                    </td>
                    <td>
                      {s(p.assignedPosition) === null ? '—' : title(String(p.assignedPosition))}
                    </td>
                  </tr>
                )
              })}
            </tbody>
          </table>
        ))}
      </div>
      <p className={CAPTION}>
        The other team&apos;s names stay hidden here, as the client hides them.
      </p>
    </Board>
  )
}

/** The lobby and the search, while the client is in either. */
export function QueueBoard({ m }: { m: LeagueMachine }) {
  const lobby = o(m.bodies.lobby)
  const search = o(m.bodies.search)
  const queue = queueName(n(o(lobby.gameConfig).queueId))
  const members = a(lobby.members).map(o)
  const inQueue = n(search.timeInQueue)
  const estimate = n(search.estimatedQueueTime)
  const me = s(o(m.bodies.summoner).puuid)
  const who = (p: J) =>
    s(p.gameName) ?? s(p.summonerName) ?? (me !== null && s(p.puuid) === me ? "You" : "A friend")
  return (
    <Board title={queue ?? 'Lobby'} span={12} aside={`${String(members.length)} in the lobby`}>
      <Measures
        items={[
          {
            k: 'Party',
            v: members.map(who).join(', ') || '—',
          },
          ...(inQueue === null
            ? []
            : [
                { k: "In queue", v: clock(inQueue) },
                ...(estimate === null ? [] : [{ k: "Usually", v: clock(estimate) }]),
              ]),
        ]}
      />
      {inQueue !== null && estimate !== null && estimate > 0 && (
        <Progress pct={Math.min(100, (inQueue / estimate) * 100)} active />
      )}
    </Board>
  )
}

/** Who is signed in: the Riot ID, the level, the ranks. */
export function ProfileBoard({ m }: { m: LeagueMachine }) {
  const sum = o(m.bodies.summoner)
  const xpIn = n(sum.xpSinceLastLevel)
  const xpLeft = n(sum.xpUntilNextLevel)
  const xpAll = xpIn !== null && xpLeft !== null ? xpIn + xpLeft : null
  const ranks = rankedQueues(m.bodies.ranked)
  const honor = n(o(m.bodies.honor).honorLevel)
  const mastery = typeof m.bodies.masteryScore === 'number' ? m.bodies.masteryScore : null
  const region = s(o(m.bodies.region).region)
  return (
    <Board title="Account" span={6} aside={region ?? undefined}>
      <div className="flex items-center gap-3.5">
        <ProfileIcon id={n(sum.profileIconId)} size={52} />
        <div className="flex min-w-0 flex-1 flex-col gap-1">
          <p className="m-0 text-[1.05rem] text-foreground [font-weight:600]">
            {s(sum.gameName) ?? '—'}
            <span className="text-muted-foreground [font-weight:450]">#{s(sum.tagLine) ?? ''}</span>
          </p>
          <p className="m-0 flex items-center gap-2 text-[0.78rem] text-muted-foreground">
            <span className="text-foreground tabular-nums">Level {num(n(sum.summonerLevel))}</span>
            {xpAll !== null && (
              <>
                <span className="w-28">
                  <Progress pct={xpAll === 0 ? 0 : ((xpIn ?? 0) / xpAll) * 100} height={4} />
                </span>
                <span className="tabular-nums">
                  {num(xpIn)} / {num(xpAll)} xp
                </span>
              </>
            )}
          </p>
        </div>
      </div>
      <table className={TABLE}>
        <thead>
          <tr className={TABLE_HEAD}>
            <th className="text-left">Ranked</th>
            <th className="text-left">Rank</th>
            <th className={NUM_CELL}>Wins</th>
            <th className={NUM_CELL}>Losses</th>
          </tr>
        </thead>
        <tbody>
          {ranks.map((q) => (
            <tr key={q.name} className={TABLE_ROW_DENSE}>
              <td className={CELL_NAME}>{q.name}</td>
              <td>
                {q.tier === null ? (
                  <span className="text-muted-foreground">Unranked</span>
                ) : (
                  `${title(q.tier)} ${q.division ?? ''} · ${num(q.lp)} LP`
                )}
              </td>
              <td className={NUM_CELL}>{num(q.wins)}</td>
              <td className={NUM_CELL}>{num(q.losses)}</td>
            </tr>
          ))}
        </tbody>
      </table>
      <Measures
        items={[
          { k: 'Mastery score', v: num(mastery) },
          { k: 'Honor level', v: num(honor) },
        ]}
      />
    </Board>
  )
}

/** Seconds as the client shows a queue timer: "3:13". */
function clock(secs: number): string {
  const t = Math.max(0, Math.round(secs))
  return `${String(Math.floor(t / 60))}:${String(t % 60).padStart(2, '0')}`
}
