import { LogBoard } from '@daedalus/ui/components/logs'
import { Changelog } from '@daedalus/ui/components/release-notes'
import { compareOf, Open, ServiceHead, verdictOf } from '@daedalus/ui/components/service-head'
import {
  Board,
  BoardGrid,
  Chip,
  Facts,
  Measures,
  Progress,
  Pulse,
  Trend,
} from '@daedalus/ui/components/viz'
import { cn } from '@daedalus/ui/lib/cn'
import { bytes, daysAgo, num } from '@daedalus/ui/lib/format'
import {
  CELL_NAME,
  CELL_QUIET,
  CELL_SUB,
  EMPTY,
  FOOT,
  NOTE,
  PHONE_SUB,
  TABLE,
  TABLE_EMPTY,
  TABLE_HEAD,
  TABLE_ROW,
  TableSection,
  WRAP_PHONE,
} from '@daedalus/ui/modules/media/view/shared'
import type { Data } from './media.jellyfin.data'

/* ── Jellyfin ─────────────────────────────────────────────────────────── */

export function JellyfinView({ d }: { d: Data }) {
  const f = jellyfinFacts({ d })

  return (
    <>
      <ServiceHead
        logo="/icon-jellyfin.svg"
        name="Jellyfin"
        version={d.version}
        versionNote="reported by your home"
        verdict={verdictOf(d.gap)}
        compare={compareOf(d.gap, 'from /System/Info')}
        lede={
          <>
            Where everything on this page ends up. Streams from the TV library, transcodes on the
            iGPU, and sits outside the VPN so home playback stays at home.
          </>
        }
        actions={<Open name="Jellyfin" host="jellyfin" />}
      />

      <BoardGrid>
        <LibraryBoard f={f} />

        <PlayingNow f={f} />

        <WhoWatches f={f} />

        <Changelog
          gap={d.gap}
          span={12}
          aside={
            d.pendingRestart ? (
              <span className={cn(NOTE, 'text-warning-ink')}>It waits for a restart</span>
            ) : (
              <span className={NOTE}>GitHub</span>
            )
          }
        />

        <JellyfinLogsBoard />
      </BoardGrid>
    </>
  )
}

/** What the page's boards read. */
function jellyfinFacts({ d }: { d: Data }) {
  const { library, counts } = d
  const total =
    library.usedBytes !== null && library.freeBytes !== null
      ? library.usedBytes + library.freeBytes
      : null
  const transcoding = d.playing.filter((s) => s.method === 'Transcode').length
  return { d, library, counts, total, transcoding }
}

type JellyfinFacts = NonNullable<ReturnType<typeof jellyfinFacts>>

/* Title, who, on what, how, and how far. The method is the column that
   matters — Transcode vs DirectPlay is the difference between a quiet box and
   a pegged iGPU — so it alone is coloured, and only when it is a transcode. */
const PLAY_GRID = cn(
  'grid items-center gap-x-6',
  'grid-cols-[minmax(0,2fr)_minmax(0,0.8fr)_minmax(0,1fr)_6.5rem_minmax(0,1.2fr)]',
  '@max-[52rem]/table:grid-cols-[minmax(0,2fr)_minmax(0,0.8fr)_6.5rem]',
  '@max-[38rem]/table:grid-cols-[minmax(0,1fr)_6.5rem]',
)
const WIDE = '@max-[52rem]/table:hidden'
const MID = '@max-[38rem]/table:hidden'

/** Who is watching what, right now: a table that is one quiet row most of the day. */
function PlayingNow({ f }: { f: JellyfinFacts }) {
  const { d, transcoding } = f
  return (
    <TableSection
      title="Playing now"
      aside={transcoding === 0 ? undefined : `${num(transcoding)} converted while it plays`}
      foot={
        <p className={FOOT}>
          Only sessions actually playing something. Every poller that has ever asked Jellyfin a
          question holds an idle session for a while afterwards, so the raw list reports an audience
          that is not in the room. Jellyfin is the one media container deliberately outside the VPN,
          so playing something at home does not go out through Switzerland and back.
        </p>
      }
    >
      <ul className={TABLE} aria-label="Playing now">
        {/* No column labels over an empty room: one quiet row is the whole answer. */}
        {d.playing.length > 0 && (
          <li aria-hidden="true" className={cn(PLAY_GRID, TABLE_HEAD)}>
            <span>Title</span>
            <span className={MID}>Who</span>
            <span className={WIDE}>On</span>
            <span>How</span>
            <span className={WIDE}>Progress</span>
          </li>
        )}
        {d.playing.length === 0 ? (
          <li className={TABLE_EMPTY}>Nobody is watching.</li>
        ) : (
          d.playing.map((s, i) => (
            <li key={`${s.user}-${String(i)}`} className={cn(PLAY_GRID, TABLE_ROW)}>
              <span className="flex min-w-0 items-center gap-2">
                <Pulse on={!s.paused} tone="ok" />
                <span className="min-w-0">
                  <span className={cn(CELL_NAME, WRAP_PHONE, 'block')}>{s.title}</span>
                  {s.sub !== null && <span className={cn(CELL_SUB, 'block')}>{s.sub}</span>}
                  <span className={PHONE_SUB}>
                    {[s.user, s.device].filter((x) => x !== null && x !== '').join(', ')}
                  </span>
                  <span className="mt-1.5 hidden @max-[38rem]/table:block">
                    <Progress pct={s.pct} tone="muted" active={!s.paused} />
                  </span>
                </span>
              </span>
              <span className={cn(CELL_QUIET, MID, 'truncate text-foreground')}>{s.user}</span>
              <span className={cn(CELL_QUIET, WIDE, 'truncate')}>{s.device ?? ''}</span>
              <span className="flex items-center gap-1.5">
                {s.method !== null &&
                  (s.method === 'Transcode' ? (
                    <Chip tone="warn">{s.method}</Chip>
                  ) : (
                    <span className={CELL_QUIET}>{s.method}</span>
                  ))}
                {s.paused && <Chip>Paused</Chip>}
              </span>
              <span className={WIDE}>
                <Progress pct={s.pct} tone="muted" active={!s.paused} />
              </span>
            </li>
          ))
        )}
      </ul>
    </TableSection>
  )
}

/** What it holds, how it grows, and the room left. */
function LibraryBoard({ f }: { f: JellyfinFacts }) {
  const { library, counts, total } = f
  const stats = [
    { k: 'Films', v: num(counts.movies) },
    { k: 'Shows', v: num(counts.series) },
    { k: 'Episodes', v: num(counts.episodes) },
    { k: 'On disk', v: bytes(library.usedBytes) },
    { k: `Free of ${bytes(total)}`, v: bytes(library.freeBytes) },
  ]
  return (
    <Board title="The library" span={12}>
      <Measures items={stats} />
      {library.growth.length > 1 && (
        <div className="mt-3">
          <Trend
            values={library.growth}
            tone="muted"
            height={72}
            say={(n, i) => {
              const ago = Math.round((1 - i / (library.growth.length - 1)) * 30)
              return `${ago === 0 ? 'Now' : ago === 1 ? 'Yesterday' : `${String(ago)} days ago`}: ${bytes(n)}`
            }}
          />
          <p className="mt-1.5 mb-0 flex justify-between text-muted-foreground text-note">
            <span>30 days ago</span>
            <span>On disk, now</span>
          </p>
        </div>
      )}
    </Board>
  )
}

function WhoWatches({ f }: { f: JellyfinFacts }) {
  const { people } = f.d
  return (
    <Board title="Who watches" span={12}>
      {people.length === 0 ? (
        <p className={EMPTY}>The list could not be read.</p>
      ) : (
        <Facts
          list
          rows={people.map((p) => ({ k: p.name, v: `Last seen ${daysAgo(p.lastSeenDays)}` }))}
        />
      )}
      <p className={FOOT}>
        Last activity, not last login. A client that stays signed in reports the second one once and
        never again, which is why an account in daily use can show a login from May.
      </p>
    </Board>
  )
}

function JellyfinLogsBoard() {
  return (
    <LogBoard
      source={{ container: 'jellyfin' }}
      title="Jellyfin logs"
      neighbours={[
        {
          source: { container: 'intel-gpu-exporter' },
          label: 'intel-gpu-exporter',
          role: 'what the iGPU is actually doing',
          note: 'The only reader of the graphics card Jellyfin transcodes on, and the only container on the home computer with no page of its own. Its metrics (gpumon_engine_usage, gpumon_power) are scraped and nothing here draws them yet. When a transcode is slow and Jellyfin’s own log says only that ffmpeg took a while, this is where "was the GPU busy or was it not being used at all" is answered. i915 is force-probed via a kernel param; a driver that failed to bind shows up here first.',
        },
      ]}
    />
  )
}

export default function JellyfinPage({ data }: { data: Data }) {
  return <JellyfinView d={data} />
}
