import { ArrowDown, Pause, Play, RotateCw, SearchIcon } from 'lucide-react'
import { cn } from '../lib/cn'
import { LEVELS, type Level, type Row } from './log-viewer-format'
import { Button } from './ui/button'
import { Input } from './ui/input'

/** The live button: a dot that says whether lines arrive, and the word for it. */
export function LiveButton({
  streaming,
  live,
  failed,
  state,
  onToggle,
  onRetry,
}: {
  streaming: boolean
  live: boolean
  failed: boolean
  state: string
  onToggle: () => void
  onRetry: () => void
}) {
  return (
    <>
      <span role="status" className="inline-flex items-center gap-2 text-ui">
        <span
          aria-hidden="true"
          className={cn(
            'size-2 rounded-full',
            streaming
              ? 'bg-success motion-safe:animate-pulse'
              : 'shadow-[inset_0_0_0_1.5px_var(--faint)]',
          )}
        />
        {state}
      </span>
      {failed ? (
        <Button type="button" size="sm" variant="outline" onClick={onRetry}>
          <RotateCw />
          Try again
        </Button>
      ) : (
        <Button
          type="button"
          size="sm"
          variant="outline"
          disabled={state === 'Loading…'}
          onClick={onToggle}
        >
          {live ? <Pause /> : <Play />}
          {live ? 'Pause' : 'Resume'}
        </Button>
      )}
    </>
  )
}

export function FindLines({
  text,
  onText,
  onFind,
}: {
  text: string
  onText: (text: string) => void
  onFind: () => void
}) {
  return (
    <form
      className="relative min-w-40 flex-[1_1_16rem] max-rail:basis-full"
      onSubmit={(e) => {
        e.preventDefault()
        onFind()
      }}
    >
      <SearchIcon
        aria-hidden="true"
        className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-muted-foreground"
      />
      <Input
        aria-label="Search the lines"
        className="pl-9"
        type="search"
        enterKeyHint="search"
        autoComplete="off"
        maxLength={200}
        placeholder="Search the lines"
        value={text}
        onChange={(e) => onText(e.currentTarget.value)}
      />
    </form>
  )
}

/** The levels that are there, the field in use, and one Clear for all of it. */
export function LineFilters({
  rows,
  shown,
  level,
  onLevel,
  field,
  onField,
  filtered,
  onClear,
  onLatest,
}: {
  rows: readonly Row[]
  shown: number
  level: Level | null
  onLevel: (level: Level | null) => void
  field: string
  onField: (field: string) => void
  filtered: boolean
  onClear: () => void
  /** Null while the newest line is in view. */
  onLatest: (() => void) | null
}) {
  const levels = (Object.keys(LEVELS) as Level[])
    .map((id) => ({ id, count: rows.filter((r) => r.level === id).length }))
    .filter((l) => l.count > 0 || l.id === level)
  return (
    <fieldset
      aria-label="Filter the lines"
      className="m-0 flex min-w-0 flex-wrap items-center gap-1.5 border-0 p-0"
    >
      {levels.map(({ id, count }) => (
        <Button
          key={id}
          type="button"
          size="sm"
          variant={level === id ? 'outline' : 'ghost'}
          aria-pressed={level === id}
          onClick={() => onLevel(level === id ? null : id)}
        >
          <span
            aria-hidden="true"
            className={cn(
              'size-2 flex-none rounded-full',
              LEVELS[id].dot ?? 'shadow-[inset_0_0_0_1.5px_var(--faint)]',
            )}
          />
          {LEVELS[id].label}
          <span className="font-normal text-muted-foreground tabular-nums">{count}</span>
        </Button>
      ))}
      <Input
        aria-label="Filter by a field, as key=value"
        className="w-48 max-rail:w-full"
        type="search"
        autoComplete="off"
        maxLength={4096}
        placeholder="key=value"
        value={field}
        onChange={(e) => onField(e.currentTarget.value)}
      />
      {filtered && (
        <Button type="button" size="sm" variant="ghost" onClick={onClear}>
          Clear
        </Button>
      )}
      <span className="ml-auto text-muted-foreground text-note tabular-nums">
        {shown === rows.length ? `${rows.length} lines` : `${shown} of ${rows.length} lines`}
      </span>
      {onLatest !== null && (
        <Button type="button" size="sm" variant="outline" onClick={onLatest}>
          <ArrowDown />
          Newest
        </Button>
      )}
    </fieldset>
  )
}
