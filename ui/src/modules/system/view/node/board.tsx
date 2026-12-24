import type { BoardInfo } from '../../../../lib/dashboard/board-info'
import { num } from '../../../../lib/format'
import { gigabyteRevision } from '../../../../lib/hardware/gigabyte'
import type { Tone } from '../../../../lib/tone'

/**
 * A computer's firmware against what the board's maker has published since
 * (lib/dashboard/board-releases.ts): MSI's download host, Gigabyte's support page. Apple's firmware
 * moves with macOS, and any other maker has no list.
 */
export function boardFacts({ info }: { info: BoardInfo }) {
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
  // Gigabyte writes no revision into SMBIOS ("x.x"); its firmware line does
  // the telling — the FA series ships on the rev 1.2 board, the F series
  // on rev 1.0/1.1 and the V2 — so the revision is inferred rather than
  // asked for, and the aside says it was.
  const revision = revisionOf(info)
  return { info, r, newest, verdict, matched, shown, revision }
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
