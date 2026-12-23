import { ChevronRight } from 'lucide-react'
import { memo, useState } from 'react'
import { colors, type Row } from './log-viewer-format'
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
      <span className="text-foreground">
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
      <span className="flex h-5 w-4 shrink-0 items-center justify-center text-muted-foreground">
        {row.fields.length > 0 && (
          <ChevronRight aria-hidden="true" className="size-3.5 group-open/record:rotate-90" />
        )}
      </span>
      <LogTime atNs={row.atNs} />
      <span
        className={colors[row.level] + ' shrink-0 w-14 rounded text-center font-medium uppercase'}
      >
        {row.level}
      </span>
      <span className="min-w-0 flex-1 whitespace-pre-wrap [overflow-wrap:anywhere]">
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
  const style = 'border-b border-subtle py-0.5 hover:bg-muted'
  const layout = 'flex items-start gap-2 leading-5'
  if (!row.fields.length) return <div className={style + ' ' + layout}>{content}</div>
  const fields = (
    <dl className="grid grid-cols-[minmax(4rem,25%)_1fr] gap-x-3 gap-y-1 rounded bg-raised p-2">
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
        <div className="ml-6 min-w-0">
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
