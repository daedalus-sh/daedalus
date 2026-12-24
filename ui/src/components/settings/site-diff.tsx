import { ChevronDownIcon } from 'lucide-react'
import type { SiteEdit } from '../../core/site'
import { cn } from '../../lib/cn'
import {
  type DiffLine,
  diffCounts,
  diffLines,
  type FoldedLine,
  foldUnchanged,
} from '../../lib/text-diff'

/** Stable keys for a diff's lines: a line's text and kind, disambiguated by
    how many identical ones came before it. */
function keyed(diff: readonly FoldedLine[]): { key: string; line: FoldedLine }[] {
  const seen = new Map<string, number>()
  return diff.map((line) => {
    const base = line.kind === 'fold' ? `fold:${String(line.count)}` : `${line.kind}:${line.text}`
    const n = seen.get(base) ?? 0
    seen.set(base, n + 1)
    return { key: `${base}#${String(n)}`, line }
  })
}

const SIGN: Record<DiffLine['kind'], string> = { same: ' ', add: '+', del: '−' }

/**
 * What an Apply would write to site.json, line by line. Folded: the Apply bar says it in words, this
 * is for who wants to see the file.
 */
export function SiteDiff({ edit }: { edit: SiteEdit }) {
  if (edit.changes.length === 0) return null
  const full = diffLines(edit.render.before ?? '', edit.render.after)
  const { added, removed } = diffCounts(full)
  const diff = foldUnchanged(full, 3)
  return (
    <details className="group overflow-hidden rounded-xl bg-raised">
      <summary className="flex min-h-11 cursor-pointer list-none items-center gap-2.5 px-4 text-ui transition-colors duration-[120ms] hover:bg-lifted [&::-webkit-details-marker]:hidden">
        <span className="font-semibold">What Apply will write</span>
        <span className="text-muted-foreground tabular-nums">
          {added} {added === 1 ? 'line' : 'lines'} in, {removed} out
        </span>
        <ChevronDownIcon
          aria-hidden="true"
          className="ml-auto size-4 text-muted-foreground transition-transform duration-150 group-open:rotate-180"
        />
      </summary>
      <pre className="fade-in m-0 max-h-80 animate-in overflow-auto border-border border-t px-4 py-2.5 font-mono text-note duration-150">
        {keyed(diff).map(({ key, line }) =>
          line.kind === 'fold' ? (
            <div key={key} className="-mx-1 flex gap-2 px-1 text-muted-foreground italic">
              <span className="w-3 flex-none select-none">⋯</span>
              <span>
                {line.count} unchanged line{line.count === 1 ? '' : 's'}
              </span>
            </div>
          ) : (
            <div
              key={key}
              className={cn(
                '-mx-1 flex gap-2 rounded-sm px-1',
                line.kind === 'del' && 'bg-danger/10 text-danger-ink',
                line.kind === 'add' && 'bg-success/10 text-foreground',
              )}
            >
              <span className="w-3 flex-none select-none text-muted-foreground">
                {SIGN[line.kind]}
              </span>
              <span className="whitespace-pre">{line.text}</span>
            </div>
          ),
        )}
      </pre>
    </details>
  )
}
