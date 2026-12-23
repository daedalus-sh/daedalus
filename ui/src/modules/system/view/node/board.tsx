import { Ago } from '../../../../components/ago'
import { OutIcon } from '../../../../components/out-icon'
import { PART, PART_DETAIL, PART_ID, PART_NAME, PartPhoto } from '../../../../components/part'
import { CELL_QUIET, TABLE, TABLE_EMPTY, TABLE_HEAD, TABLE_ROW } from '../../../../components/table'
import { TableSection } from '../../../../components/table-section'
import { MONO_FACE } from '../../../../components/tokens'
import { Board, BoardGrid, Chip } from '../../../../components/viz'
import { cn } from '../../../../lib/cn'
import type { BoardInfo } from '../../../../lib/dashboard/board-info'
import type { NodeSystemData } from '../../../../lib/dashboard/node-system'
import { bytes, DASH, num, shortVendor } from '../../../../lib/format'
import { partMatching } from '../../../../lib/hardware/catalog'
import { gigabyteRevision } from '../../../../lib/hardware/gigabyte'
import type { Tone } from '../../../../lib/tone'
import { Facts, Measures } from './facts'
import { CAPTION, EMPTY, MONO, NOTE } from './shared'

/* ── Motherboard ──────────────────────────────────────────────────────── */

/**
 * The board, its firmware, and what the maker has published since — for the
 * server's and a computer's alike.
 *
 * Build already names the board. This tab exists for the one question
 * Build refuses to answer — "am I behind?" — and answers it from the maker's
 * list (lib/dashboard/board-releases.ts): MSI's download host, which names
 * every package by board code and version and puts a one-page note at the
 * front of each; Gigabyte's support page, which refuses plain clients and is
 * read by the server's own browser instead. Apple's firmware moves with macOS.
 * For any other maker the tab says there is no feed and leaves the version
 * alone.
 */
export function BoardView({ info }: { info: BoardInfo }) {
  const f = boardFacts({ info })

  return (
    <div className="flex flex-col gap-10">
      <BoardGrid>
        <TheBoardBoard f={f} />

        <FirmwareBoard f={f} />
      </BoardGrid>

      <Panel f={f} />
    </div>
  )
}

/** What the page's boards read. */
function boardFacts({ info }: { info: BoardInfo }) {
  const r = info.releases
  const newest = r.releases[0]
  const verdict: { tone: Tone; label: string } =
    r.make === null
      ? { tone: 'muted', label: 'no feed' }
      : r.releases.length === 0
        ? { tone: 'muted', label: 'no list' }
        : r.behind === null
          ? { tone: 'muted', label: 'not on the list' }
          : r.behind === 0
            ? { tone: 'ok', label: 'newest' }
            : { tone: r.behind >= 4 ? 'bad' : 'warn', label: `${num(r.behind)} behind` }
  // Only what is ahead of the running firmware, and the running one to
  // anchor it. The releases before it are history the board has already
  // lived through, and a list of twenty-two where three matter buried the
  // three. When nothing could be counted the whole list stands, and the
  // foot says so.
  const matched = r.running !== null && r.releases.some((x) => x.version === r.running)
  const shown = r.behind === null ? r.releases : r.releases.slice(0, r.behind + (matched ? 1 : 0))
  const part = partMatching('board', info.model)
  // Gigabyte writes no revision into SMBIOS ("x.x"); its firmware line does
  // the telling — the FA series ships on the rev 1.2 board, the F series
  // on rev 1.0/1.1 and the V2 — so the revision is inferred rather than
  // asked for, and the aside says it was.
  const revision = revisionOf(info)
  return { info, r, newest, verdict, matched, shown, part, revision }
}

type BoardFacts = NonNullable<ReturnType<typeof boardFacts>>

const HEADLINE = 'm-0 text-section text-foreground tabular-nums font-semibold'

function TheBoardBoard({ f }: { f: BoardFacts }) {
  const { info, part, revision } = f
  return (
    <Board
      title="The board"
      span={4}
      aside={
        <span className={NOTE}>
          {revision === null
            ? 'revision unstated'
            : revision.inferred
              ? `rev ${revision.rev}, from the firmware line`
              : `rev ${revision.rev}`}
        </span>
      }
    >
      <div className={PART}>
        {part !== null && <PartPhoto part={part} />}
        <div className={PART_ID}>
          <strong className={PART_NAME}>{info.model ?? DASH}</strong>
          <span className={PART_DETAIL}>
            {shortVendor(info.vendor)}
            {info.form !== null && `, ${info.form}`}
          </span>
        </div>
      </div>
      <Facts
        rows={[
          { k: 'Firmware', v: <span className={MONO}>{info.bios.version ?? DASH}</span> },
          { k: 'Built', v: info.bios.date ?? DASH },
          { k: 'Firmware by', v: shortVendor(info.bios.vendor) },
          { k: 'Maker', v: shortVendor(info.vendor) },
        ]}
      />
    </Board>
  )
}

function FirmwareBoard({ f }: { f: BoardFacts }) {
  const { info, r, newest, verdict } = f
  return (
    <Board title="Firmware" span={8} aside={<Chip tone={verdict.tone}>{verdict.label}</Chip>}>
      {/* The focal point: where the firmware is, and where the maker is. */}
      <div className="flex flex-col gap-1.5">
        <span className="text-note text-muted-foreground">running → newest</span>
        <p className={HEADLINE}>
          {r.running ?? info.bios.version ?? DASH}
          <span className="mx-2.5 text-muted-foreground font-normal">→</span>
          <span
            className={
              r.behind !== null && r.behind > 0 ? 'text-foreground' : 'text-muted-foreground'
            }
          >
            {newest?.version ?? DASH}
          </span>
        </p>
      </div>
      <Measures
        items={[
          { k: 'published', v: newest?.date ?? DASH },
          { k: 'newer', v: r.behind === null ? DASH : num(r.behind) },
        ]}
      />
      <p className={CAPTION}>
        {r.make === 'msi' && r.error === null && r.releases.length > 0 && (
          <>
            Read from MSI&rsquo;s download host
            {r.checkedAt !== null && (
              <>
                {' '}
                <Ago at={r.checkedAt} />
              </>
            )}
            .
          </>
        )}
        {r.make === 'msi' && r.error !== null && <>{r.error}. </>}
        {r.releases.length > 0 && r.behind === null && (
          <>
            The running version {info.bios.version ?? ''} is on none of these, so nothing is
            counted.{' '}
          </>
        )}
        {r.make === 'gigabyte' && r.releases.length > 0 && (
          <>
            Read from Gigabyte&rsquo;s support page
            {r.checkedAt !== null && (
              <>
                {' '}
                <Ago at={r.checkedAt} />
              </>
            )}
            . {r.note}
          </>
        )}
        {r.make === 'gigabyte' && r.releases.length === 0 && <>{r.error}</>}
        {r.make === 'apple' && <>{r.error} It comes with macOS.</>}
        {r.make === null && <>The maker is not known, so there is nothing to compare with.</>}
      </p>
    </Board>
  )
}

/* The releases, as a table: version · date · what changed · package. The
   title already counts the newer ones, so no row says "newer" — only the
   running one is marked, as the line the rest are measured from. */
const REL_GRID = cn(
  'grid items-start gap-x-6',
  'grid-cols-[5rem_6rem_minmax(0,1fr)_6rem]',
  '@max-[40rem]/table:grid-cols-[5rem_minmax(0,1fr)_5rem]',
)
const REL_MID = '@max-[40rem]/table:hidden'

function Panel({ f }: { f: BoardFacts }) {
  const { r, shown } = f
  return (
    <TableSection
      title={
        r.releases.length === 0
          ? 'Releases'
          : r.behind === null
            ? `${num(r.releases.length)} releases`
            : r.behind === 0
              ? 'Nothing newer'
              : `${num(r.behind)} newer`
      }
      aside={
        r.source === null ? undefined : (
          <span className={MONO}>{r.source.replace(/^https?:\/\//, '')}</span>
        )
      }
    >
      <ul className={TABLE}>
        <li aria-hidden="true" className={cn(REL_GRID, TABLE_HEAD)}>
          <span>Version</span>
          <span className={REL_MID}>Published</span>
          <span>What changed</span>
          <span className="text-right">Package</span>
        </li>
        {r.releases.length === 0 && (
          <li className={TABLE_EMPTY}>
            {r.make === 'apple'
              ? 'Apple ships firmware inside macOS updates.'
              : r.make === 'gigabyte'
                ? (r.error ?? 'No list from Gigabyte yet.')
                : r.make === null
                  ? 'No maker feed for this board.'
                  : (r.error ?? 'Nothing read yet.')}
          </li>
        )}
        {shown.map((rel) => {
          const running = rel.version === r.running
          return (
            <li key={rel.version} className={cn(REL_GRID, TABLE_ROW, 'py-3.5')}>
              <span className="flex flex-col items-start gap-1">
                <span
                  className={cn(
                    MONO_FACE,
                    'text-ui',
                    running ? 'text-muted-foreground' : 'text-foreground',
                  )}
                >
                  {rel.version}
                </span>
                {running && <Chip tone="ok">running</Chip>}
              </span>
              <span className={cn(CELL_QUIET, REL_MID)}>{rel.date ?? DASH}</span>
              {rel.notes.length === 0 ? (
                <span className={CELL_QUIET}>no note in the package</span>
              ) : (
                <span className="flex min-w-0 flex-col gap-0.5 text-ui text-subdued">
                  {rel.notes.map((n) => (
                    <span key={n}>{n}</span>
                  ))}
                </span>
              )}
              <span className={cn(CELL_QUIET, 'text-right')}>
                {rel.url === null ? (
                  bytes(rel.sizeBytes)
                ) : (
                  <a
                    href={rel.url}
                    target="_blank"
                    rel="noreferrer"
                    className="text-muted-foreground no-underline hover:text-foreground"
                  >
                    {bytes(rel.sizeBytes)} <OutIcon />
                  </a>
                )}
              </span>
            </li>
          )
        })}
      </ul>
    </TableSection>
  )
}

/** The same view over a computer's own report. */
export function NodeBoardView({ d }: { d: NodeSystemData }) {
  const t = d.telemetry
  if (t === null) return null
  if (d.releases === null) {
    return <p className={EMPTY}>The maker&rsquo;s list was not read. Open this page again.</p>
  }
  return (
    <BoardView
      info={{
        vendor: t.machine.board_manufacturer ?? t.machine.manufacturer,
        model: t.machine.board_product ?? t.machine.model,
        revision: null,
        form: t.machine.form,
        bios: {
          vendor: t.machine.bios_vendor,
          version: t.machine.bios_version,
          date: t.machine.bios_date,
        },
        releases: d.releases,
      }}
    />
  )
}

/** The board's revision: as SMBIOS states it, or as the firmware line implies it. */
function revisionOf(info: BoardInfo): { rev: string; inferred: boolean } | null {
  if (info.revision !== null && info.revision !== 'x.x' && info.revision.trim() !== '') {
    return { rev: info.revision, inferred: false }
  }
  if (info.releases.make === 'gigabyte') {
    const g = gigabyteRevision(info.bios.version)
    if (g !== null) return { rev: g.rev, inferred: true }
  }
  return null
}
