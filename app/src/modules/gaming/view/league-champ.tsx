import { NUM_CELL } from '../../../components/modules/parts'
import { CELL_NAME, CELL_SUB, TABLE, TABLE_HEAD, TABLE_ROW_DENSE } from '../../../components/table'
import { CAPTION } from '../../../components/tokens'
import { Board, Chip, Facts } from '../../../components/viz'
import type { LeagueMachine } from '../../../core/league/read'
import { num } from '../../../lib/format'

// Champion select and the account: what the client says before a game.
// Riot's shapes, read defensively — a field that is not there is a dash.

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
  const name = (id: unknown) => {
    const x = n(id)
    return x === null || x === 0 ? null : (champions[x] ?? `#${String(x)}`)
  }
  const banList = (v: unknown) =>
    a(v)
      .map(name)
      .filter((x): x is string => x !== null)
      .join(', ') || '—'
  return (
    <Board
      title="Champion select"
      span={12}
      aside={`${s(timer.phase) ?? ''} · ${num(Math.round((n(timer.adjustedTimeLeftInPhase) ?? 0) / 1000))}s left`}
    >
      <Facts
        rows={[
          { k: 'Your bans', v: banList(bans.myTeamBans) },
          { k: 'Their bans', v: banList(bans.theirTeamBans) },
        ]}
      />
      {(['myTeam', 'theirTeam'] as const).map((side) => (
        <table key={side} className={TABLE}>
          <thead>
            <tr className={TABLE_HEAD}>
              <th className="text-left">{side === 'myTeam' ? 'Your team' : 'Their team'}</th>
              <th className="text-left">Role</th>
              <th className={NUM_CELL}>Spells</th>
            </tr>
          </thead>
          <tbody>
            {a(b[side]).map((x) => {
              const p = o(x)
              const picked = name(p.championId)
              const hover = name(p.championPickIntent)
              return (
                <tr key={String(p.cellId)} className={TABLE_ROW_DENSE}>
                  <td>
                    <p className={CELL_NAME}>
                      {picked ?? (hover === null ? '—' : `${hover} (hovering)`)}{' '}
                      {n(p.cellId) === me && <Chip tone="accent">you</Chip>}
                    </p>
                    <p className={CELL_SUB}>
                      {s(p.gameName) ?? s(p.summonerName) ?? 'hidden by the client'}
                    </p>
                  </td>
                  <td>{s(p.assignedPosition) ?? '—'}</td>
                  <td className={NUM_CELL}>
                    {num(n(p.spell1Id))} · {num(n(p.spell2Id))}
                  </td>
                </tr>
              )
            })}
          </tbody>
        </table>
      ))}
      <p className={CAPTION}>
        The other team&apos;s names stay hidden, as the client hides them. Champion names come from
        the client&apos;s own list, read every minute.
      </p>
    </Board>
  )
}

/** Who is signed in, their ranks, and where the client is. */
export function ProfileBoard({ m }: { m: LeagueMachine }) {
  const sum = o(m.bodies.summoner)
  const ranked = o(m.bodies.ranked)
  const queues = a(ranked.queues).map(o)
  const lobby = o(m.bodies.lobby)
  const search = o(m.bodies.search)
  const gq = o(o(lobby.gameConfig))
  return (
    <>
      <Board title="Account" span={6}>
        <Facts
          rows={[
            {
              k: 'Riot ID',
              v:
                s(sum.gameName) === null
                  ? '—'
                  : `${String(sum.gameName)}#${String(sum.tagLine ?? '')}`,
            },
            { k: 'Level', v: num(n(sum.summonerLevel)) },
            {
              k: 'To next level',
              v:
                n(sum.xpUntilNextLevel) === null
                  ? '—'
                  : `${num(n(sum.xpSinceLastLevel))} / ${num((n(sum.xpSinceLastLevel) ?? 0) + (n(sum.xpUntilNextLevel) ?? 0))} xp`,
            },
          ]}
        />
        <table className={TABLE}>
          <thead>
            <tr className={TABLE_HEAD}>
              <th className="text-left">Queue</th>
              <th className="text-left">Rank</th>
              <th className={NUM_CELL}>LP</th>
              <th className={NUM_CELL}>W / L</th>
            </tr>
          </thead>
          <tbody>
            {queues.map((q) => (
              <tr key={String(q.queueType)} className={TABLE_ROW_DENSE}>
                <td className={CELL_NAME}>{s(q.queueType) ?? '—'}</td>
                <td>
                  {s(q.tier) === null || q.tier === 'NONE'
                    ? 'unranked'
                    : `${String(q.tier)} ${String(q.division ?? '')}`}
                </td>
                <td className={NUM_CELL}>{num(n(q.leaguePoints))}</td>
                <td className={NUM_CELL}>
                  {num(n(q.wins))} / {num(n(q.losses))}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </Board>
      <Board title="Lobby" span={6}>
        {m.bodies.lobby === undefined ? (
          <p className={CAPTION}>Not in a lobby.</p>
        ) : (
          <Facts
            rows={[
              { k: 'Queue', v: num(n(gq.queueId)) },
              { k: 'Mode', v: s(gq.gameMode) ?? '—' },
              { k: 'Members', v: String(a(lobby.members).length) },
              {
                k: 'Search',
                v:
                  s(search.searchState) === null
                    ? '—'
                    : `${String(search.searchState)} · ${num(n(search.timeInQueue))}s of ~${num(n(search.estimatedQueueTime))}s`,
              },
            ]}
          />
        )}
      </Board>
    </>
  )
}
