import { X } from 'lucide-react'
import type { ReactNode } from 'react'
import { Button } from '../ui/button'

// The small parts of the log: a key's cap, a chosen filter, and the place of lines not read yet.

export const Key = ({ children }: { children: string }) => (
  <kbd className="inline-grid size-5 place-items-center rounded-[5px] bg-raised font-sans text-axis">
    {children}
  </kbd>
)

export function Chosen({ onDrop, children }: { onDrop: () => void; children: ReactNode }) {
  return (
    <button
      type="button"
      onClick={onDrop}
      title="Take it away"
      className="inline-flex h-7 max-w-64 cursor-pointer items-center gap-1.5 rounded-full border-0 bg-raised px-3 font-medium text-foreground text-note max-rail:h-9"
    >
      <span className="truncate">{children}</span>
      <X aria-hidden="true" className="size-3.5 flex-none text-muted-foreground" />
    </button>
  )
}

export const Waiting = () => (
  <div aria-hidden="true">
    {Array.from({ length: 12 }, (_, i) => (
      // biome-ignore lint/suspicious/noArrayIndexKey: they are all the same.
      <div key={i} className="flex min-h-7 items-center gap-3">
        <span className="h-3 w-14 rounded bg-raised" />
        <span className="h-3 w-24 rounded bg-raised" />
        <span className="h-3 flex-1 rounded bg-raised" />
      </div>
    ))}
  </div>
)

/** No line to show: of what was asked, or at all in this time. */
export function Nothing({
  narrowed,
  onClear,
  longer,
  onLonger,
}: {
  narrowed: boolean
  onClear: () => void
  /** The next longer time there is to look at. */
  longer: string | undefined
  onLonger: () => void
}) {
  return (
    <div className="flex flex-wrap items-center gap-3 py-6 text-muted-foreground text-ui">
      {narrowed ? 'No line is like that in this time.' : 'It wrote nothing in this time.'}
      {narrowed ? (
        <Button variant="outline" size="sm" onClick={onClear}>
          Clear
        </Button>
      ) : (
        longer !== undefined && (
          <Button variant="outline" size="sm" onClick={onLonger}>
            {`Look back ${longer}`}
          </Button>
        )
      )}
    </div>
  )
}
