import { DASH } from '../lib/format'
import type { Tone } from '../lib/tone'
import { InfoHint } from './hint'
import type { CompareRow } from './service-head'
import { Chip } from './viz'

/** The numbers behind the verdict, in a panel. */
export function CompareFacts({ rows }: { rows: CompareRow[] }) {
  return (
    <ul className="m-0 flex list-none flex-col p-0">
      {rows.map((r) => (
        <li
          key={r.k}
          className="flex flex-wrap items-baseline justify-between gap-x-5 border-border border-t py-2 text-ui"
        >
          <span className="text-muted-foreground">{r.k}</span>
          <span className="tabular-nums [overflow-wrap:anywhere]">{r.v ?? DASH}</span>
          <span className="basis-full text-muted-foreground text-note">{r.note}</span>
        </li>
      ))}
    </ul>
  )
}

/**
 * The verdict, with what produced it one hover away.
 *
 * "current" is the answer; the versions it was compared against are the
 * working. As headline cards those comparisons would read as unrelated
 * numbers competing for the same glance, restating what the one word already
 * says. The reveal mechanics — and why `title` is not the mechanism — live on
 * InfoHint.
 */
export function VersionCompare({
  verdict,
  rows,
}: {
  verdict: { label: string; tone: Tone }
  rows: CompareRow[]
}) {
  // Up to date is the norm on most service pages, so it is a quiet chip; only
  // a version that differs from it — behind, a moved tag — carries colour.
  const tone: Tone = verdict.tone === 'ok' ? 'muted' : verdict.tone
  if (rows.length === 0) return <Chip tone={tone}>{verdict.label}</Chip>

  return (
    <InfoHint
      // Position and size only — InfoHint owns the reveal and the card chrome.
      className="relative inline-flex cursor-default rounded-sm before:absolute before:-inset-x-1 before:-inset-y-3 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring"
      cardClassName="top-[calc(100%+0.5rem)] left-0 flex w-max max-w-[19rem] flex-col gap-2.5 px-3 py-2.5 max-[40rem]:fixed max-[40rem]:inset-x-3 max-[40rem]:top-auto max-[40rem]:bottom-3 max-[40rem]:w-auto max-[40rem]:max-w-none"
      trigger={<Chip tone={tone}>{verdict.label}</Chip>}
    >
      {rows.map((r) => (
        <span key={r.k} className="grid grid-cols-[1fr_auto] items-baseline gap-x-3 gap-y-0.5">
          <span className="text-note text-muted-foreground font-medium">{r.k}</span>
          <span className="font-mono text-ui text-foreground tabular-nums font-medium [overflow-wrap:anywhere]">
            {r.v ?? DASH}
          </span>
          <span className="col-span-full text-note text-muted-foreground">{r.note}</span>
        </span>
      ))}
    </InfoHint>
  )
}
