// Wanted › Seerr: what people asked for, and how far each request has got.

import { LogBoard } from '@daedalus/ui/components/logs'
import { Changelog } from '@daedalus/ui/components/release-notes'
import { compareOf, Open, ServiceHead, verdictOf } from '@daedalus/ui/components/service-head'
import { Board, BoardGrid, Chip, Measures, RankRow } from '@daedalus/ui/components/viz'
import { cn } from '@daedalus/ui/lib/cn'
import { daysAgo, num } from '@daedalus/ui/lib/format'
import type { PageOption } from '@daedalus/ui/lib/modules/pages'
import {
  CELL_NAME,
  CELL_QUIET,
  EMPTY,
  FOOT,
  LIST,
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

/* Title takes the slack; status beside it is the column that decides whether
   the row needs you, so only the statuses that do (pending, declined, failed)
   are coloured. Kind and requester repeat down the table: quiet, and the first
   to go. */
const REQ_GRID = cn(
  'grid items-center gap-x-6',
  'grid-cols-[minmax(0,2fr)_6.5rem_4.5rem_minmax(0,1fr)_6.5rem]',
  '@max-[38rem]/table:grid-cols-[minmax(0,1fr)_auto_6rem] @max-[38rem]/table:gap-x-3',
)
const WIDE = '@max-[38rem]/table:hidden'

const sayStatus = (s: string) => s.charAt(0).toUpperCase() + s.slice(1)

/** Available is where every request ends up: quiet. In progress is plain ink; a request that needs somebody is a chip. */
function RequestStatus({
  status,
  tone,
}: {
  status: string
  tone: Data['seerr']['requests'][number]['tone']
}) {
  if (tone === 'ok' || tone === 'muted')
    return <span className={CELL_QUIET}>{sayStatus(status)}</span>
  if (tone === 'info') return <span className="text-note text-foreground">{sayStatus(status)}</span>
  return (
    <span>
      <Chip tone={tone}>{sayStatus(status)}</Chip>
    </span>
  )
}

export function SeerrPage({ d }: { d: Data['seerr'] }) {
  const { counts } = d
  const maxRequests = Math.max(...d.people.map((p) => p.requests), 1)

  return (
    <>
      <ServiceHead
        logo="/icon-seerr.svg"
        name="Seerr"
        version={d.version}
        versionNote="reported by the app"
        verdict={verdictOf(d.gap)}
        compare={compareOf(d.gap, 'from /api/v1/status')}
        lede={
          <>
            The front door. Somebody asks for a film or a series here, and if it is approved Seerr
            hands it straight to Radarr or Sonarr.
          </>
        }
        actions={<Open name="Seerr" host="seerr" />}
      />

      <BoardGrid>
        <TableSection
          title="Asked for lately"
          aside={`${num(counts.total)} in all`}
          foot={
            <p className={FOOT}>
              Titles are looked up per request: a request record carries a TMDB id and nothing else,
              so Seerr resolves the name the same way its own interface does.
            </p>
          }
        >
          <ul className={TABLE} aria-label="Recent requests">
            {d.requests.length > 0 && (
              <li aria-hidden="true" className={cn(REQ_GRID, TABLE_HEAD)}>
                <span>Title</span>
                <span>State</span>
                <span className={WIDE}>Kind</span>
                <span className={WIDE}>Asked by</span>
                <span className="text-right">Asked</span>
              </li>
            )}
            {d.requests.length === 0 ? (
              <li className={TABLE_EMPTY}>Nothing yet.</li>
            ) : (
              d.requests.map((r, i) => (
                <li key={`${r.title}-${String(i)}`} className={cn(REQ_GRID, TABLE_ROW)}>
                  <div className="min-w-0">
                    <span className={cn(CELL_NAME, WRAP_PHONE, 'block font-medium')}>
                      {r.title}
                    </span>
                    <p className={PHONE_SUB}>
                      {r.kind === 'tv' ? 'Show' : 'Film'}, {r.by}
                    </p>
                  </div>
                  <RequestStatus status={r.status} tone={r.tone} />
                  <span className={cn(CELL_QUIET, WIDE)}>{r.kind === 'tv' ? 'Show' : 'Film'}</span>
                  <span className={cn(CELL_QUIET, WIDE, 'truncate')}>{r.by}</span>
                  <span className={cn(CELL_QUIET, 'whitespace-nowrap text-right')}>
                    {daysAgo(r.ageDays)}
                  </span>
                </li>
              ))
            )}
          </ul>
        </TableSection>

        <Board title="Where they are" span={6}>
          <Measures
            items={[
              {
                k: 'Waiting for you',
                v: num(counts.pending),
                tone: (counts.pending ?? 0) > 0 ? 'warn' : undefined,
              },
              { k: 'Approved', v: num(counts.approved) },
              { k: 'On their way', v: num(counts.processing) },
              { k: 'Here', v: num(counts.available) },
              { k: 'Declined', v: num(counts.declined) },
            ]}
          />
          <p className={FOOT}>
            Waiting for you is the only one that needs a person: everything else is either the
            machinery working or a decision already taken.
          </p>
        </Board>

        <Board title="Who asks" span={6}>
          {d.people.length === 0 ? (
            <p className={EMPTY}>Nobody yet.</p>
          ) : (
            <ul className={`${LIST} gap-0.5`}>
              {d.people.map((p) => (
                <RankRow
                  key={p.name}
                  name={p.name}
                  value={p.requests}
                  max={maxRequests}
                  meta={<span>{p.requests === 1 ? 'request' : 'requests'}</span>}
                />
              ))}
            </ul>
          )}
        </Board>

        <Changelog
          gap={d.gap}
          span={12}
          aside={
            d.selfBehind !== null && d.selfBehind > 0 ? (
              <span className={NOTE}>{num(d.selfBehind)} changes behind, it says</span>
            ) : (
              <span className={NOTE}>GitHub</span>
            )
          }
        />

        <LogBoard source={{ container: 'seerr' }} title="Seerr logs" />
      </BoardGrid>
    </>
  )
}

// Seerr's place on the Wanted switch: the category keeps the order, this page
// draws it (lib/modules/tabs.ts `withOptions`).
export const options: readonly PageOption<Data>[] = [
  { value: 'seerr', label: 'Seerr', dot: (d) => d.seerr.version !== null },
]

export default function SeerrSection({ data }: { data: Data }) {
  return <SeerrPage d={data.seerr} />
}
