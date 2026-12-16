import { memo, type ReactNode } from 'react'
import { colors, type Row } from './log-viewer-format'

// Limit markup even when a one-character filter matches an entire line.
function highlight(text: string, filter: string) {
  if (!filter) return text
  const spans: ReactNode[] = []
  let from = 0
  for (let i = 0; i < 64; i++) {
    const at = text.indexOf(filter, from)
    if (at < 0) break
    spans.push(
      text.slice(from, at),
      <mark className="bg-warning/30 text-foreground" key={at}>
        {filter}
      </mark>,
    )
    from = at + filter.length
  }
  return [...spans, text.slice(from)]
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
  const time = new Date(Number(BigInt(row.atNs) / 1000000n))
  const message = row.fields.find(([key]) => /^(message|msg)$/i.test(key))?.[1]
  const compact = row.lineCount && row.fields.length > 0
  const summary = message || (row.line.trimStart().startsWith('[') ? 'Array' : 'Object')
  const showMatch = filter && !summary.includes(filter) && row.line.includes(filter)
  const content = (
    <>
      <time className="mr-2 text-muted-foreground" title={time.toISOString()}>
        {time.toLocaleDateString()}{' '}
        {time.toLocaleTimeString(undefined, {
          hourCycle: 'h23',
          hour: '2-digit',
          minute: '2-digit',
          second: '2-digit',
          fractionalSecondDigits: 3,
        })}
      </time>
      <span
        className={
          colors[row.level] + ' mr-2 inline-block w-14 rounded text-center font-medium uppercase'
        }
      >
        {row.level}
      </span>
      <bdi>{highlight(compact ? summary : row.line, filter)}</bdi>
      {compact && (
        <span className="ml-2 text-muted-foreground">
          {row.lineCount} lines{showMatch ? ' · match inside' : ''}
        </span>
      )}
      {row.shortened && ' … [shortened]'}
    </>
  )
  const style = 'border-b border-subtle py-1 whitespace-pre-wrap break-all hover:bg-muted'
  if (!row.fields.length) return <div className={style}>{content}</div>
  return (
    <details className={style}>
      <summary className="cursor-pointer">{content}</summary>
      {compact && (
        <pre className="my-2 whitespace-pre-wrap break-all rounded bg-muted p-2">
          <bdi>{highlight(row.line, filter)}</bdi>
        </pre>
      )}
      <dl className="grid grid-cols-[minmax(4rem,25%)_1fr] gap-x-3 gap-y-1 rounded bg-raised p-2">
        {row.fields.map(([key, value], i) => (
          // biome-ignore lint/suspicious/noArrayIndexKey: immutable logfmt records can repeat identical fields.
          <div className="contents" key={key + ':' + i}>
            <dt className="text-info">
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
    </details>
  )
})
