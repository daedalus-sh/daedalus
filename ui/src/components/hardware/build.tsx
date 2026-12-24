import { cn } from '../../lib/cn'
import type { Piece } from '../../lib/hardware/piece'
import { PartPicture } from './part-picture'

// What a machine is built of: a picture for each part, its name, and one line. The same for the
// server, a computer, a phone and a tablet.

/** A name that breaks between its words alone: never inside "16-inch" or "B760M-P". */
function Whole({ words }: { words: string }) {
  return words.split(/(\S*-\S*)/).map((w, i) =>
    w.includes('-') ? (
      // biome-ignore lint/suspicious/noArrayIndexKey: the pieces of one name keep their places
      <span key={i} className="whitespace-nowrap">
        {w}
      </span>
    ) : (
      w
    ),
  )
}

export function Build({ of, className }: { of: readonly Piece[]; className?: string }) {
  return (
    <ul
      aria-label="What it is built of"
      className={cn(
        'm-0 grid list-none grid-cols-3 gap-x-5 gap-y-7 p-0 @max-[44rem]/page:grid-cols-2 max-rail:gap-x-3',
        className,
      )}
    >
      {of.map((p) => (
        <li key={p.id} className="min-w-0">
          <PartPicture
            p={p}
            className="flex h-36 w-full items-center justify-center rounded-xl bg-raised p-5 max-rail:h-28 max-rail:p-3"
          />
          <p className="m-0 mt-2.5 line-clamp-3 font-semibold text-body" title={p.shown ?? p.name}>
            <Whole words={p.shown ?? p.name} />
          </p>
          {p.what !== undefined && (
            <p className="m-0 truncate text-muted-foreground text-note tabular-nums">{p.what}</p>
          )}
        </li>
      ))}
    </ul>
  )
}
