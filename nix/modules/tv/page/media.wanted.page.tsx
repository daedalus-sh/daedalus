import { LogBoard, type LogNeighbour } from '@daedalus/ui/components/logs'
import { Changelog } from '@daedalus/ui/components/release-notes'
import { compareOf, Open, ServiceHead, verdictOf } from '@daedalus/ui/components/service-head'
import { Board, BoardGrid, Chip, Measures } from '@daedalus/ui/components/viz'
import { cn } from '@daedalus/ui/lib/cn'
import { DASH, num } from '@daedalus/ui/lib/format'
import type { PageOption } from '@daedalus/ui/lib/modules/pages'
import {
  CELL_QUIET,
  FOOT,
  MONO,
  NOTE,
  PHONE_SUB,
  TABLE,
  TABLE_EMPTY,
  TABLE_HEAD,
  TABLE_ROW,
  TableSection,
  WRAP_PHONE,
} from '@daedalus/ui/modules/media/view/shared'
import type { Data } from './media.wanted.data'

/* Provider, its status, when it may be asked again. */
const PROV_GRID = cn(
  'grid items-center gap-x-6',
  'grid-cols-[minmax(0,1fr)_minmax(0,1fr)_8rem]',
  '@max-[38rem]/table:grid-cols-[minmax(0,1fr)_auto]',
)

/* ── Bazarr — reached from the Wanted switch above ────────────────────── */

const BAZARR_NEIGHBOURS: readonly LogNeighbour[] = [
  {
    source: { container: 'subgen' },
    label: 'Subgen',
    role: 'Whisper, for the subtitles nobody published',
    note: 'Registered with Bazarr as the `whisperai` provider. When an episode has no subtitles anywhere, this transcribes the audio instead. It runs on the CPU, so a single film can take a long time and the only evidence it is working is here.',
  },
]

/** As they call themselves. */
const NAMES: Record<string, string> = {
  opensubtitlescom: 'OpenSubtitles',
  subf2m: 'Subf2m',
  subtitulamostv: 'SubtitulamosTV',
  whisperai: 'Whisper, on the home computer',
  yifysubtitles: 'YIFY Subtitles',
}

export function BazarrPage({ d }: { d: Data['bazarr'] }) {
  const throttled = d.providers.filter((p) => !p.ok)

  return (
    <>
      <ServiceHead
        logo="/icon-bazarr.svg"
        name="Bazarr"
        version={d.version}
        versionNote="reported by the app"
        verdict={verdictOf(d.gap)}
        compare={compareOf(d.gap, 'from /api/system/status')}
        lede={
          <>
            Subtitles for what the others downloaded. It reads Sonarr&rsquo;s and Radarr&rsquo;s
            libraries directly: it decides only what is missing words, never what exists.
          </>
        }
        actions={<Open name="Bazarr" host="bazarr" />}
      />

      <BoardGrid>
        <TableSection
          title="Providers"
          aside={
            throttled.length === 0 ? (
              'All answer'
            ) : (
              <span className="text-warning-ink">{num(throttled.length)} made to wait</span>
            )
          }
          foot={
            <p className={FOOT}>
              The table that explains a subtitle which never arrives. A throttled provider answers
              nothing and reports no error, so &ldquo;none found&rdquo; and &ldquo;we are not
              currently allowed to ask&rdquo; look identical everywhere except here.
            </p>
          }
        >
          <ul className={TABLE} aria-label="Subtitle providers">
            {d.providers.length > 0 && (
              <li aria-hidden="true" className={cn(PROV_GRID, TABLE_HEAD)}>
                <span>Provider</span>
                <span>State</span>
                <span className="text-right @max-[38rem]/table:hidden">Retry</span>
              </li>
            )}
            {d.providers.length === 0 ? (
              <li className={TABLE_EMPTY}>Could not read the provider list.</li>
            ) : (
              d.providers.map((p) => (
                <li key={p.name} className={cn(PROV_GRID, TABLE_ROW)}>
                  <div className="min-w-0">
                    <span className={cn('block text-foreground', WRAP_PHONE)}>
                      {NAMES[p.name] ?? p.name}
                    </span>
                    {p.retry !== '-' && (
                      <p className={cn(PHONE_SUB, 'text-warning-ink')}>Asked again {p.retry}</p>
                    )}
                  </div>
                  {/* Answering is the norm: quiet. Throttled is the row to read. */}
                  <span>
                    {p.ok ? (
                      <span className={CELL_QUIET}>
                        {p.status === 'Good' ? 'Answers' : p.status}
                      </span>
                    ) : (
                      <Chip tone="warn">{p.status}</Chip>
                    )}
                  </span>
                  <span
                    className={cn(
                      CELL_QUIET,
                      'text-right @max-[38rem]/table:hidden',
                      p.retry !== '-' && 'text-warning-ink',
                    )}
                  >
                    {p.retry === '-' ? '' : p.retry}
                  </span>
                </li>
              ))
            )}
          </ul>
        </TableSection>

        <Board title="Still missing" span={12}>
          <Measures
            items={[
              { k: 'Episodes', v: num(d.wanted.episodes) },
              { k: 'Films', v: num(d.wanted.movies) },
            ]}
          />
          <p className="m-0 mt-3 text-muted-foreground">
            It works with Sonarr {d.linked.sonarr ?? DASH} and Radarr {d.linked.radarr ?? DASH}.
          </p>
          <p className={FOOT}>
            The two versions are Bazarr&rsquo;s own view of the *arrs it is wired to. It is a cheap
            cross-check that both connections are live, since a broken one reports zero missing
            rather than an error.
          </p>
        </Board>

        <Changelog
          gap={d.gap}
          span={8}
          aside={
            d.subgen === null ? (
              <span className={NOTE}>GitHub</span>
            ) : (
              <span className={NOTE}>
                Subgen <span className={MONO}>{d.subgen}</span>
              </span>
            )
          }
        />

        <LogBoard
          source={{ container: 'bazarr' }}
          title="Bazarr logs"
          neighbours={BAZARR_NEIGHBOURS}
        />
      </BoardGrid>
    </>
  )
}

// Bazarr's place on the Wanted switch: the category keeps the order, this page
// draws it (lib/modules/tabs.ts `withOptions`).
export const options: readonly PageOption<Data>[] = [
  { value: 'bazarr', label: 'Bazarr', dot: (d) => d.bazarr.version !== null },
]

export default function BazarrSection({ data }: { data: Data }) {
  return <BazarrPage d={data.bazarr} />
}
