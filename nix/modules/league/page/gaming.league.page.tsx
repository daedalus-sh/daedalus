import { usePoll } from '@daedalus/ui/components/poll'
import { ScreenBoard } from '@daedalus/ui/components/screen-board'
import { ServiceHead } from '@daedalus/ui/components/service-head'
import { CAPTION } from '@daedalus/ui/components/tokens'
import { BoardGrid, type Tone } from '@daedalus/ui/components/viz'
import { ago } from '@daedalus/ui/lib/format'
import { useState } from 'react'
import { patchOf } from './board'
import { accountKnown, ChampSelectBoard, ProfileBoard, QueueBoard } from './champ'
import { FormBoard, GamesBoard } from './games'
import type { Data } from './gaming.league.data'
import { LiveBoards } from './live'
import { PHASE } from './parts'
import { RawBoard } from './raw'
import type { LeagueMachine } from './read'
import { fetchLeagueGamesFn, fetchLeagueLiveFn } from './server'

/**
 * League of Legends, as the machines' agents read it on loopback — the
 * client's API and, during a game, the game's own (../machine/).
 * The page follows the moment: in a game, the picture of the game and the
 * live scoreboard come first; in champion select, the picks; in the
 * client, the account and the games. It reads the live half every second
 * and the kept games every fifteen.
 */
export default function LeagueView({ data }: { data: Data }) {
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
      <>
        <Head m={null} patch={null} />
        <p className={CAPTION}>
          Nothing has been played yet. Open League of Legends on a computer that has Daedalus, and
          this page fills within seconds.
        </p>
      </>
    )
  }
  const phase = m.client?.running ? (m.client.phase ?? null) : null
  const queueing = phase === 'Lobby' || phase === 'Matchmaking' || phase === 'ReadyCheck'
  const builds = m.bodies.builds as { version?: unknown } | undefined
  const patch = patchOf(typeof builds?.version === 'string' ? builds.version : null)

  return (
    <>
      <Head m={m} patch={patch} />
      <BoardGrid>
        <ScreenBoard m={m} integration="league" alt="The League of Legends game window" />
        {phase === 'ChampSelect' && m.bodies.champSelect !== undefined && (
          <ChampSelectBoard body={m.bodies.champSelect} champions={m.champions} />
        )}
        {m.live !== null && (
          <LiveBoards live={m.live} at={m.liveAt} champions={m.champions} patch={patch} />
        )}
        {queueing && <QueueBoard m={m} />}
        <ProfileBoard m={m} />
        <FormBoard games={games.games} names={m.champions} wide={!accountKnown(m)} />
        <GamesBoard games={games.games} names={m.champions} />
        <RawBoard m={m} storage={games.storage} policy={live.policy} />
      </BoardGrid>
    </>
  )
}

/** The page's head: the client's patch, where it runs, what it is doing. */
function Head({ m, patch }: { m: LeagueMachine | null; patch: string | null }) {
  const c = m?.client ?? null
  const errors = Object.entries(c?.errors ?? {})
  const verdict: { label: string; tone: Tone } =
    c === null
      ? { label: 'not seen', tone: 'muted' }
      : !c.running
        ? { label: 'closed', tone: 'muted' }
        : errors.length > 0
          ? { label: `${String(errors.length)} reads failing`, tone: 'warn' }
          : { label: PHASE[c.phase ?? ''] ?? 'running', tone: 'ok' }
  return (
    <ServiceHead
      logo="/icon-league-of-legends.svg"
      name="League of Legends"
      version={patch === null ? null : `patch ${patch}`}
      versionNote={m === null ? undefined : `on ${m.name}`}
      verdict={verdict}
      compare={
        c === null || m === null
          ? []
          : [
              {
                k: 'Last heard',
                v: ago(c.at, Date.now()),
                note: `from the agent on ${m.name}`,
              },
              { k: 'Installed in', v: c.install, note: 'where the launcher recorded it' },
              {
                k: 'Connection',
                v: c.tls === 'pinned' ? "Riot's certificate" : c.tls === null ? null : 'unverified',
                note:
                  c.tls === 'pinned'
                    ? 'both APIs checked against the root Riot ships'
                    : 'loopback only, without checking the certificate',
              },
              ...errors.map(([k, v]) => ({ k: 'Failing', v: k, note: v })),
            ]
      }
      lede="What the agent reads from the League client: your account, champion select, every game the client lists, and each game you play, second by second."
    />
  )
}
