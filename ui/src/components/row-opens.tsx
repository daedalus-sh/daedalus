import { cn } from '../lib/cn'
import { Chevron } from './image-row'

/** The end of a table row that opens in place. The press is the row's; a key presses this. */
export function RowOpens({
  open,
  label,
  busy = false,
}: {
  open: boolean
  label: string
  busy?: boolean
}) {
  return (
    <button
      type="button"
      aria-expanded={open}
      aria-label={label}
      aria-busy={busy}
      className="relative inline-grid size-8 cursor-pointer place-items-center rounded-lg border-0 bg-transparent p-0 after:absolute after:-inset-1"
    >
      <Chevron
        open={open}
        className={cn('mr-0', busy && 'animate-pulse motion-reduce:animate-none')}
      />
    </button>
  )
}
