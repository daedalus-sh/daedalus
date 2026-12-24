import { Search } from 'lucide-react'
import { type ReactNode, useState } from 'react'
import { cn } from '../lib/cn'
import { num } from '../lib/format'
import { useEsc } from './esc'
import { Button } from './ui/button'
import { Input } from './ui/input'

/** Finds in the list below it, as you type. */
export function Find({
  value,
  onChange,
  label = 'Find by name',
  className,
}: {
  value: string
  onChange: (v: string) => void
  label?: string
  className?: string
}) {
  return (
    <div className={cn('relative block w-[208px] max-rail:w-full', className)}>
      <Search
        aria-hidden="true"
        className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-muted-foreground"
      />
      <Input
        type="search"
        aria-label={label}
        placeholder={label}
        value={value}
        onChange={(e) => onChange(e.target.value)}
        className="h-8 rounded-[16px] bg-raised pl-9 shadow-none max-rail:h-11 max-rail:rounded-[22px]"
      />
    </div>
  )
}

/** The end of a list that is cut: how much of it this is, and the way to the rest and back. */
function More({ shown, total, onToggle }: { shown: number; total: number; onToggle: () => void }) {
  return (
    <p className="m-0 mt-2.5 flex items-center gap-3.5 text-note text-muted-foreground tabular-nums">
      {shown < total ? `${num(shown)} of ${num(total)}` : `All ${num(total)}`}
      <Button
        type="button"
        variant="ghost"
        size="sm"
        aria-expanded={shown >= total}
        className="-ml-2 text-foreground"
        onClick={onToggle}
      >
        {shown < total ? 'Show all' : 'Show fewer'}
      </Button>
    </p>
  )
}

/** The first `n` of a list and the way to the rest. A list that is searched is whole. */
export function useCut<T>(
  list: readonly T[],
  n: number,
  whole = false,
): { shown: readonly T[]; more: ReactNode } {
  const [all, setAll] = useState(false)
  useEsc(all && !whole, () => setAll(false))
  // One or two more than fit are simply shown.
  if (whole || list.length <= n + 2) return { shown: list, more: null }
  const shown = all ? list : list.slice(0, n)
  return {
    shown,
    more: <More shown={shown.length} total={list.length} onToggle={() => setAll(!all)} />,
  }
}
