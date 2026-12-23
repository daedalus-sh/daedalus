import { ImageRow } from '../../../components/image-row'
import { LogBoard } from '../../../components/logs'
import { KeyValue, QuietState } from '../../../components/modules/parts'
import { Changelog, ReleaseNotes } from '../../../components/release-notes'
import { In } from '../../../components/service/parts'
import { ServiceHead } from '../../../components/service-head'
import { EMPTY, FOOT, MONO, NOTE } from '../../../components/tokens'
import { Board, BoardGrid, Chip, Stat, StatStrip } from '../../../components/viz'
import type { GamingData } from '../data'
import { VersionBoard } from './minecraft-update'
import { RosterBoard } from './roster'
import { EventsSection, NewerGame, Unknown } from './shared'

/**
 * Paper, and the only tab here whose numbers are live.
 *
 * It leads with the same fact Factorio does — the version, because a client on
 * the wrong one cannot join — but everything under it comes from the server
 * itself, via the status ping. That is deliberate: the ping is part of the
 * protocol, so it keeps answering across version bumps, where every metrics
 * PLUGIN would have to be re-vetted on each one.
 *
 * "Answering" is therefore a stronger claim than the dot on most tabs, which
 * reads an HTTP probe; this one reads the game.
 */
export function MinecraftView({ data }: { data: Extract<GamingData, { tab: 'minecraft' }> }) {
  const f = minecraftFacts({ data })
  const { mc, builds, roster, behind, stale } = f

  return (
    <>
      <ServiceHead
        logo="/icon-minecraft.svg"
        name="Minecraft"
        version={mc.version}
        versionNote={mc.build === null ? 'running' : `running Paper build ${mc.build}`}
        verdict={
          mc.version === null
            ? { label: 'unknown', tone: 'muted' }
            : stale
              ? { label: 'behind a release', tone: 'warn' }
              : { label: 'current', tone: 'ok' }
        }
        compare={[
          {
            k: 'Latest release',
            v: mc.latestVersion,
            note: stale ? 'clients on this cannot join' : 'this is what is running',
          },
          {
            k: 'Server reports',
            v: mc.reported,
            note: 'what the ping handshake said, which should echo the pin',
          },
        ]}
        lede={
          <>
            Paper, near-vanilla. Everyone connects to <span className={MONO}>{mc.connect}</span>, at
            home or away: pi-hole answers with the LAN address, Cloudflare with the public one.
          </>
        }
        state={
          mc.healthy === null ? (
            <Chip tone="muted">Not asked</Chip>
          ) : mc.healthy ? (
            <QuietState>It answers</QuietState>
          ) : (
            <Chip tone="bad">It does not answer</Chip>
          )
        }
      />

      <StatStrip>
        <Stat
          label="Players"
          value={mc.players ?? <Unknown />}
          sub={mc.maxPlayers === null ? undefined : `Of ${String(mc.maxPlayers)}`}
          spark={mc.online}
        />
        <Stat
          label="Ping"
          value={mc.ping === null ? <Unknown /> : (mc.ping * 1000).toFixed(0)}
          unit="ms"
          // Not decoration: the status ping runs on the main thread, so this
          // climbing is the first cheap sign of tick pressure — visible here
          // before anyone in the room says the word lag.
          tone={mc.ping !== null && mc.ping > 1 ? 'warn' : undefined}
          title="Round trip of the server-list ping, which the main thread answers."
        />
        <Stat
          label="Paper"
          value={behind === 0 ? 'Newest' : behind}
          sub={behind === 0 ? undefined : 'Changes behind'}
        />
      </StatStrip>

      {stale && (
        <NewerGame id="minecraft">
          Minecraft {mc.latestVersion} is out. Players on it cannot join {mc.version}.
        </NewerGame>
      )}

      <BoardGrid>
        <In part="changed">
          <VersionBoard
            version={mc.version}
            build={mc.build}
            latest={mc.latestVersion}
            players={mc.players}
            update={data.update}
            initialStatus={data.versionStatus}
          />

          <Panel f={f} />
        </In>

        {data.update.commits.behind.length > 0 && (
          <Changelog
            build={data.update.commits}
            span={data.update.notes.length > 0 ? 6 : 12}
            title={`Paper for ${data.update.options.find((o) => o.newGame)?.version ?? 'the next game'}`}
            aside={<span className={NOTE}>papermc</span>}
            foot={
              <p className={FOOT}>
                The newest fifteen commits in Paper's builds for the newer game, newest last, each
                prefixed with its build. What is still landing is the best read of how ready it is.
              </p>
            }
          />
        )}

        <RosterBoard
          rows={roster}
          historyUnavailable={data.logState === 'disabled' || data.logState === 'unavailable'}
        />

        <Changelog
          build={builds}
          span={12}
          aside={<span className={NOTE}>papermc</span>}
          foot={
            <p className={FOOT}>
              Commits rather than releases: Paper cuts a build per handful of them, so the subjects
              matter more than the count. Each links to the real commit. The server jar is
              downloaded fresh for this version and build on every start, so a bump here is a
              restart away.
            </p>
          }
        />

        <ComingsAndGoingsSection f={f} />

        <In part="health">
          <HowItIsRunBoard f={f} />
        </In>

        <In part="changed">
          <ContainersBoard f={f} />
        </In>

        <MinecraftLogsBoard />
      </BoardGrid>
    </>
  )
}

/** What the page's boards read. */
function minecraftFacts({ data }: { data: Extract<GamingData, { tab: 'minecraft' }> }) {
  const { minecraft: mc, builds, events, roster } = data
  const behind = builds.behind.length
  // Being behind on BUILDS is routine — Paper cuts several a day. Being behind
  // on the game is the one that stops people joining, so it is the verdict.
  const stale = mc.latestVersion !== null && mc.version !== null && mc.latestVersion !== mc.version
  return { data, mc, builds, events, roster, behind, stale }
}

type MinecraftFacts = NonNullable<ReturnType<typeof minecraftFacts>>

function Panel({ f }: { f: MinecraftFacts }) {
  const { data } = f
  return (
    data.update.notes.length > 0 && (
      <Board
        title={`What ${data.update.notes[0]?.version ?? ''} brings`}
        span={data.update.commits.behind.length > 0 ? 6 : 12}
        aside={<span className={NOTE}>mojang</span>}
      >
        <ReleaseNotes releases={data.update.notes} />
        <p className={FOOT}>
          Mojang's own release notes for every release after the one running, from the launcher's
          feed — the first bullets of each section; the version links to the full page on the wiki.
        </p>
      </Board>
    )
  )
}

function ComingsAndGoingsSection({ f }: { f: MinecraftFacts }) {
  return (
    <EventsSection
      events={f.events}
      window="Last 7 days"
      empty={
        f.data.logState === 'disabled' || f.data.logState === 'unavailable'
          ? 'Player history is unavailable.'
          : 'Nobody joined this week.'
      }
    >
      {/* The log is the record — see joinsAndLeaves in data/minecraft.ts. */}
      <p className={FOOT}>
        Parsed from the server’s log in Loki, newest first. The panel below is the whole log; this
        is the part about people.
      </p>
    </EventsSection>
  )
}

function HowItIsRunBoard({ f }: { f: MinecraftFacts }) {
  const { mc } = f
  return (
    <Board title="How it is run" span={12}>
      <KeyValue
        rows={[
          { k: 'Address', v: <span className={MONO}>{mc.connect}</span> },
          {
            k: 'Who gets in',
            v: 'A Minecraft account that is on the list',
          },
          {
            k: 'From outside',
            v: 'The router passes TCP 25565 on. Minecraft has no TLS, so it cannot use the tunnel',
          },
          {
            k: 'World',
            v: 'A dataset of its own, so it can go back alone',
          },
          {
            k: 'Copies',
            v: 'An archive every night, snapshots every 15 minutes, and a second disk every hour',
          },
        ]}
      />
    </Board>
  )
}

function ContainersBoard({ f }: { f: MinecraftFacts }) {
  const { data } = f
  return (
    <Board
      title="Containers"
      span={12}
      aside={<span className={NOTE}>The server and what measures it</span>}
    >
      {data.images.length === 0 ? (
        <p className={EMPTY}>No version is known.</p>
      ) : (
        <ul className="m-0 flex list-none flex-col gap-2 p-0">
          {data.images.map((r) => (
            <ImageRow key={r.container} r={r} status={data.imageStatus} />
          ))}
        </ul>
      )}
      <p className={FOOT}>
        The images, not the game: the server image is itzg's, which downloads the Paper jar above on
        every start, and minecraft-monitor turns the status ping into the numbers on this page. Open
        a row for its release notes and the update — the same row Server › Updates draws.
      </p>
    </Board>
  )
}

function MinecraftLogsBoard() {
  return (
    <LogBoard
      source={{ container: 'minecraft' }}
      title="Minecraft logs"
      neighbours={[
        {
          source: { container: 'minecraft-monitor' },
          label: 'minecraft-monitor',
          role: 'the exporter',
          note: 'The status-ping exporter behind the players and ping numbers. Errors here mean the page reads "not scraped", not that the server is down.',
        },
        {
          source: { unit: 'minecraft-roster' },
          label: 'minecraft-roster',
          role: 'the whitelist sync',
          note: 'Hands the roster to the running server after every start and every Apply that moves it.',
        },
        {
          source: { unit: 'daedalus-version-update@.service' },
          label: 'daedalus-version-update',
          role: 'the version updater',
          note: 'What an Update above did, phase by phase — the build, the snapshot, the verify, any rollback.',
        },
        {
          source: { unit: 'minecraft-backup' },
          label: 'minecraft-backup',
          role: 'the nightly archive',
          note: 'The quiesced world archive written to the data pool every night.',
        },
      ]}
    />
  )
}
