import { DAY_TIME, LocalTime } from '@daedalus/ui/components/ago'
import { LogBoard } from '@daedalus/ui/components/logs'
import { NUM_CELL, SECTION_SPAN } from '@daedalus/ui/components/modules/parts'
import { ReleaseNotes, UpgradeChain } from '@daedalus/ui/components/release-notes'
import { In } from '@daedalus/ui/components/service/parts'
import { Open, ServiceHead } from '@daedalus/ui/components/service-head'
import {
  CELL_QUIET,
  TABLE,
  TABLE_HEAD,
  TABLE_LINK,
  TABLE_ROW,
  TABLE_ROW_LINK,
} from '@daedalus/ui/components/table'
import { TableSection } from '@daedalus/ui/components/table-section'
import { EMPTY, FOOT, MONO } from '@daedalus/ui/components/tokens'
import { BoardGrid, Chip, Stat, StatStrip } from '@daedalus/ui/components/viz'
import { cn } from '@daedalus/ui/lib/cn'
import { dated } from '@daedalus/ui/lib/home'
import type { GamingData } from '@daedalus/ui/modules/gaming/data'
import { EventsSection, NewerGame, Unknown } from '@daedalus/ui/modules/gaming/view/shared'
import { FactorioVersionBoard } from './factorio-update'

/**
 * Live only at second hand — see `FactorioData['live']` in data/factorio.ts.
 * No player count, because RCON never leaves ofsm's netns; the stat strip
 * carries what the log and the container gauge can honestly say.
 */
export default function FactorioView({ data }: { data: Extract<GamingData, { tab: 'factorio' }> }) {
  const f = factorioFacts({ data })
  const { factorio, live, events, behind, current } = f

  return (
    <>
      <ServiceHead
        logo="/icon-factorio.webp"
        name="Factorio"
        version={factorio.installed}
        versionNote="running, re-downloaded on every start"
        verdict={
          current
            ? { label: 'current', tone: 'ok' }
            : { label: `${String(behind)} behind`, tone: 'warn' }
        }
        compare={[
          {
            k: 'Stable',
            v: factorio.stable,
            note: current ? 'this is what is running' : 'what this server should be on',
          },
        ]}
        lede={
          <>
            Headless server behind ofsm. Players connect to{' '}
            <span className={MONO}>{factorio.connect}</span>, the one UDP port the router forwards
            inward.
          </>
        }
        actions={<Open name="its manager" href={factorio.adminUrl} />}
      />

      <StatStrip>
        <Stat
          label="The game"
          value={live.game === null ? <Unknown /> : live.game === 'running' ? 'Running' : 'Stopped'}
          tone={live.game === 'stopped' ? 'warn' : undefined}
          sub={
            live.since === null ? (
              'No log in 30 days'
            ) : (
              <>
                Since <LocalTime at={live.since} opts={DAY_TIME} />
              </>
            )
          }
          title="The newest start/stop line in the server’s own log. The manager keeps running either way."
        />
        <Stat
          label="Its manager"
          value={live.containerUp === null ? <Unknown /> : live.containerUp ? 'Running' : 'Stopped'}
          tone={live.containerUp === false ? 'bad' : undefined}
          sub="Starts and stops the game"
        />
        {/* A count computed from an empty log and one computed from an
            unreachable Loki are the same array — only claim zero when the
            same query proved it could read the stream at all. */}
        <Stat
          label="Joins"
          value={
            events.length === 0 && live.game === null ? (
              <Unknown />
            ) : (
              events.filter((e) => e.kind === 'join').length
            )
          }
          sub="In 30 days"
        />
      </StatStrip>

      {behind > 0 && factorio.stable !== null && (
        <NewerGame id="factorio">
          Factorio {factorio.stable} is out. Players on it cannot join {factorio.installed}.
        </NewerGame>
      )}

      <BoardGrid>
        <In part="changed">
          <FactorioVersionBoard
            installed={factorio.installed}
            options={data.options}
            gameRunning={live.game === null ? null : live.game === 'running'}
            initialStatus={data.versionStatus}
          />

          <Panel f={f} />
        </In>

        <ComingsAndGoingsSection f={f} />

        <FromTheDevsSection f={f} />

        {/* Grafana itself rather than a log viewer of our own — see the note
            in components/logs.tsx; nix/modules/monitoring allows this
            frame-ancestor. */}
        <LogBoard source={{ container: 'factorio' }} title="Factorio logs" />
      </BoardGrid>
    </>
  )
}

/** What the page's boards read. */
function factorioFacts({ data }: { data: Extract<GamingData, { tab: 'factorio' }> }) {
  const { factorio, news, live, events } = data
  const behind = factorio.behind.length
  const current = behind === 0 && factorio.installed !== null
  return { data, factorio, news, live, events, behind, current }
}

type FactorioFacts = NonNullable<ReturnType<typeof factorioFacts>>

function Panel({ f }: { f: FactorioFacts }) {
  const { data, factorio, behind, current } = f
  return (
    <TableSection
      title={current ? 'Release notes' : `${String(behind)} to apply`}
      aside="wiki.factorio.com"
      className={cn(SECTION_SPAN[12], 'mt-0')}
    >
      {/* A section rather than a card: with nothing pending it holds one row,
          and a card round one row is mostly frame. The chain lives here
          rather than in a panel of its own for the same reason. */}
      <UpgradeChain behind={factorio.behind} />
      <ReleaseNotes releases={data.changelog} running={factorio.installed} />
      {/* These two captions sit side by side, so each says what it is
          rather than what logs are — and neither may claim the other's
          job. This one is the record of what changed. */}
      <p className={FOOT}>
        {current
          ? 'What the running build shipped, '
          : 'Everything between the running build and stable, '}
        parsed from the wiki’s page source. Open one for the fixes; the link inside goes to the full
        section.
      </p>
    </TableSection>
  )
}

/* The feed: the post and when. Its kind is said only when it is the exception. */
const NEWS_GRID =
  'grid grid-cols-[minmax(0,1fr)_7rem] items-center gap-x-6 @max-[34rem]/table:grid-cols-1 @max-[34rem]/table:gap-y-0.5'

function FromTheDevsSection({ f }: { f: FactorioFacts }) {
  const { news } = f
  return (
    <TableSection title="From its makers" aside="factorio.com/blog" className={SECTION_SPAN[12]}>
      {news.length === 0 ? (
        <p className={EMPTY}>The posts could not be read.</p>
      ) : (
        <ul className={TABLE}>
          <li className={cn(NEWS_GRID, TABLE_HEAD)}>
            <span>Post</span>
            <span className={cn(NUM_CELL, '@max-[34rem]/table:hidden')}>Published</span>
          </li>
          {news.map((n) => (
            <li key={n.url} className={cn(NEWS_GRID, TABLE_ROW, TABLE_ROW_LINK)}>
              <span className="flex min-w-0 items-center gap-2">
                <a
                  href={n.url}
                  target="_blank"
                  rel="noreferrer"
                  className={cn(TABLE_LINK, 'text-ui text-foreground @min-[34rem]/table:truncate')}
                  title={
                    n.kind === 'fff' ? 'Friday Facts' : n.kind === 'release' ? 'release' : 'post'
                  }
                >
                  {n.title}
                </a>
                {/* A release post is the exception; the Friday Facts are the norm. */}
                {n.kind === 'release' && <Chip tone="info">Release</Chip>}
              </span>
              <span className={cn(CELL_QUIET, NUM_CELL, '@max-[34rem]/table:text-left')}>
                {dated(n.date)}
              </span>
            </li>
          ))}
        </ul>
      )}
      {/* Not "release posts are the changelog": the structured changelog
          is the release-notes panel above. */}
      <p className={FOOT}>
        The studio’s own feed, which points forward: Friday Facts are about what is being built.
        What has landed is the release-notes panel above.
      </p>
    </TableSection>
  )
}

function ComingsAndGoingsSection({ f }: { f: FactorioFacts }) {
  return (
    <EventsSection
      events={f.events}
      window="Last 30 days"
      empty={
        f.data.logState === 'disabled' || f.data.logState === 'unavailable'
          ? 'Player history is unavailable.'
          : 'Nobody joined this month.'
      }
    >
      {/* Read from the log, as on Minecraft — see gameLines in data/factorio.ts. */}
      <p className={FOOT}>
        Parsed from the server’s log in Loki, newest first: the game announces every arrival and
        departure with a <span className={MONO}>[JOIN]</span>/<span className={MONO}>[LEAVE]</span>{' '}
        line. The panel below is the whole log; this is the part about people.
      </p>
    </EventsSection>
  )
}
