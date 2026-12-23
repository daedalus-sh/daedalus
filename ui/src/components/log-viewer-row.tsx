import { ChevronRight } from 'lucide-react'
import { memo, useState } from 'react'
import { cn } from '../lib/cn'
import { LEVELS, type Row } from './log-viewer-format'
import { highlight, RecordPanel } from './log-viewer-json'

const dateFormat = new Intl.DateTimeFormat('en-GB', { day: '2-digit', month: 'short' })
const timeFormat = new Intl.DateTimeFormat('en-GB', {
  hourCycle: 'h23',
  hour: '2-digit',
  minute: '2-digit',
  second: '2-digit',
})

export function LogTime({ atNs }: { atNs: string }) {
  const time = new Date(Number(BigInt(atNs) / 1000000n))
  const iso = time.toISOString()
  return (
    <time
      dateTime={iso}
      title={iso.slice(0, 19) + '.' + atNs.padStart(9, '0').slice(-9) + 'Z'}
      className="inline-flex shrink-0 items-baseline gap-2 whitespace-nowrap tabular-nums"
    >
      <span className="text-muted-foreground">{dateFormat.format(time)}</span>
      <span className="text-muted-foreground">
        {timeFormat.format(time)}
        <span className="text-muted-foreground">
          .{String(time.getMilliseconds()).padStart(3, '0')}
        </span>
      </span>
    </time>
  )
}

export const LogLine = memo(function LogLine({
  row,
  filter,
  onField,
}: {
  row: Row
  filter: string
  onField: (query: string) => void
}) {
  const [open, setOpen] = useState(false)
  const structured = row.fields.length > 0 && /^[\s]*[[{]/.test(row.line)
  const message = row.fields.find(([key]) => /^(message|msg)$/i.test(key))?.[1]
  const compact = row.lineCount && row.fields.length > 0
  const summary = message || (row.line.trimStart().startsWith('[') ? 'Array' : 'Object')
  const showMatch = filter && !summary.includes(filter) && row.line.includes(filter)
  const content = (
    <>
      <span
        className={cn(
          'flex h-7 w-3.5 shrink-0 items-center justify-center text-muted-foreground max-rail:h-5',
          row.fields.length === 0 && 'max-rail:hidden',
        )}
      >
        {row.fields.length > 0 && (
          <ChevronRight aria-hidden="true" className="size-3.5 group-open/record:rotate-90" />
        )}
      </span>
      <LogTime atNs={row.atNs} />
      <span
        title={LEVELS[row.level].label}
        className={cn(
          'relative mt-2.5 size-2 max-rail:mt-1.5 flex-none rounded-full',
          LEVELS[row.level].dot,
        )}
      >
        <span className="sr-only">{LEVELS[row.level].label}</span>
      </span>
      <span
        className={cn(
          'min-w-0 flex-1 whitespace-pre-wrap [overflow-wrap:anywhere] max-rail:basis-full',
          (row.level === 'error' || row.level === 'fatal') && 'text-danger-ink',
          (row.level === 'debug' || row.level === 'trace') && 'text-muted-foreground',
        )}
      >
        <bdi>{highlight(compact ? summary : row.line, filter)}</bdi>
        {compact && (
          <span className="ml-2 text-muted-foreground">
            {row.lineCount} lines{showMatch ? ' · match inside' : ''}
          </span>
        )}
        {row.shortened && ' … [shortened]'}
      </span>
    </>
  )
  const style = '-mx-3 rounded-md px-3 hover:bg-raised'
  const layout =
    'flex min-h-7 items-start gap-2.5 leading-7 max-rail:flex-wrap max-rail:gap-x-2 max-rail:gap-y-0 max-rail:py-1.5 max-rail:leading-5'
  if (!row.fields.length) return <div className={style + ' ' + layout}>{content}</div>
  const fields = (
    <dl className="grid grid-cols-[minmax(4rem,25%)_1fr] gap-x-3 gap-y-1 rounded-lg bg-raised p-3 leading-5">
      {row.fields.map(([key, value], i) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: immutable logfmt records can repeat identical fields.
        <div className="contents" key={key + ':' + i}>
          <dt className="text-foreground">
            <bdi>{key}</bdi>
          </dt>
          <dd>
            <button
              type="button"
              title="Filter loaded lines by this field"
              className="text-left whitespace-pre-wrap hover:underline"
              onClick={() => onField(key + '=' + value)}
            >
              <bdi>{value || '""'}</bdi>
            </button>
          </dd>
        </div>
      ))}
    </dl>
  )
  return (
    <details
      className={style + ' group/record'}
      onToggle={(event) => setOpen(event.currentTarget.open)}
    >
      <summary className={layout + ' cursor-pointer list-none [&::-webkit-details-marker]:hidden'}>
        {content}
      </summary>
      {open && (
        <div className="mb-2 ml-6 min-w-0 max-rail:ml-0">
          {structured ? (
            <RecordPanel raw={row.line} filter={filter}>
              {fields}
            </RecordPanel>
          ) : (
            fields
          )}
        </div>
      )}
    </details>
  )
})
