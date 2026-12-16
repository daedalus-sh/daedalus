import { memo, type ReactNode, useEffect, useState } from 'react'
import { colors, type Level, matchesField, parseLog } from './log-viewer-format'
import type { LogSource } from './logs'
import { Button } from './ui/button'
import { Input } from './ui/input'

type Props = {
  source: LogSource
  window: string
  title: string
  foot?: ReactNode
  children: ReactNode
}
type Entry = { atNs: string; line: string; shortened: boolean; level?: string }
type Row = Entry & ReturnType<typeof parseLog> & { id: number }
type State = 'Loading…' | 'Live' | 'Paused' | 'Unavailable' | 'Ended' | 'Frame'
const limit = 200

export async function readPages(
  body: ReadableStream<Uint8Array>,
  receive: (entries: Entry[], gap: boolean) => void,
) {
  const reader = body.getReader()
  const decoder = new TextDecoder('utf-8', { fatal: true })
  let pending = ''
  let first = true
  let sequence = 0
  try {
    for (;;) {
      const { value, done } = await reader.read()
      if (done) {
        if (decoder.decode() || first || pending) throw new Error('Incomplete page')
        return
      }
      pending += decoder.decode(value, { stream: true })
      let end = pending.indexOf('\n')
      while (end >= 0) {
        if (end > 300000) throw new Error('Oversized page')
        const page = JSON.parse(pending.slice(0, end))
        pending = pending.slice(end + 1)
        const gap = first ? page.truncated : page.gap
        const rows = first ? page.entries : page.events
        if (typeof gap !== 'boolean' || !Array.isArray(rows) || rows.length > limit)
          throw new Error('Invalid page')
        const entries = rows.map((row) => {
          if (!first && row.sequence !== ++sequence) throw new Error('Interrupted stream')
          const entry = first ? row : row.entry
          if (
            !/^\d{1,20}$/.test(entry.atNs) ||
            typeof entry.atNs !== 'string' ||
            (entry.level !== undefined &&
              (typeof entry.level !== 'string' || !Object.hasOwn(colors, entry.level))) ||
            typeof entry.line !== 'string' ||
            entry.line.length > 4096 ||
            typeof entry.shortened !== 'boolean'
          )
            throw new Error('Invalid entry')
          return entry as Entry
        })
        receive(entries, gap)
        first = false
        end = pending.indexOf('\n')
      }
      if (pending.length > 300000) throw new Error('Oversized page')
    }
  } finally {
    await reader.cancel().catch(() => {})
  }
}

export function LogViewer(props: Props) {
  if (typeof document === 'undefined' || !document.documentElement.hasAttribute('data-log-viewer'))
    return <>{props.children}</>
  return <Viewer {...props} />
}
function Viewer({ source, window: range, title, foot, children }: Props) {
  const [text, setText] = useState('')
  const [filter, setFilter] = useState('')
  const [mode, setMode] = useState<'history' | 'live' | 'freeze'>('history')
  const live = mode === 'live'
  const [level, setLevel] = useState<Level | null>(null)
  const [field, setField] = useState('')
  const [attempt, retry] = useState(0)
  const [rows, setRows] = useState<Row[]>([])
  const [state, setState] = useState<State>('Loading…')
  const [gap, setGap] = useState(false)
  const target = JSON.stringify(source)
  useEffect(() => {
    if (mode === 'freeze') return
    const abort = new AbortController()
    let counter = attempt * limit
    setRows([])
    setGap(false)
    setState('Loading…')
    async function run() {
      const res = await fetch('/api/log-viewer', {
        method: 'POST',
        mode: 'same-origin',
        credentials: 'same-origin',
        redirect: 'error',
        cache: 'no-store',
        headers: { 'content-type': 'application/json' },
        signal: abort.signal,
        body: JSON.stringify({ source: JSON.parse(target), window: range, filter, live }),
      })
      if (abort.signal.aborted) return
      if (res.status === 404) {
        setState('Frame')
        return
      }
      if (
        !res.ok ||
        !res.body ||
        !res.headers.get('content-type')?.startsWith('application/x-ndjson')
      )
        throw new Error('Unavailable')
      await readPages(res.body, (entries, missing) => {
        if (abort.signal.aborted) return
        const next = entries
          .map((entry) => ({ ...entry, ...parseLog(entry.line, entry.level), id: ++counter }))
          .reverse()
        if (missing) setGap(true)
        if (next.length) setRows((prev) => [...next, ...prev].slice(0, limit))
        setState(live ? 'Live' : 'Paused')
      })
      if (live && !abort.signal.aborted) {
        setGap(true)
        setRows([])
        setState('Ended')
      }
    }
    void run().catch(() => {
      if (!abort.signal.aborted) {
        setRows([])
        setState('Unavailable')
      }
    })
    return () => abort.abort()
  }, [target, range, filter, live, attempt, mode])
  const visible = rows.filter(
    (row) => (!level || row.level === level) && matchesField(row.fields, field),
  )
  if (state === 'Frame') return <>{children}</>
  return (
    <>
      <form
        className="flex flex-wrap items-center gap-2"
        onSubmit={(e) => {
          e.preventDefault()
          if (!live) setMode('history')
          if (text === filter) retry((v) => v + 1)
          setFilter(text)
        }}
      >
        <Input
          aria-label="Search log text"
          className="min-w-32 flex-1"
          type="search"
          autoComplete="off"
          maxLength={200}
          placeholder="Search exact text across this range"
          value={text}
          onChange={(e) => setText(e.currentTarget.value)}
        />
        <Button type="submit" size="sm" variant="outline">
          Find
        </Button>
        <Button
          type="button"
          size="sm"
          variant="outline"
          aria-pressed={live}
          onClick={() => {
            if (live && state === 'Live') {
              setMode('freeze')
              setState('Paused')
            } else setMode(live ? 'history' : 'live')
          }}
        >
          {live
            ? state === 'Live'
              ? 'Pause'
              : 'Stop live'
            : mode === 'freeze'
              ? 'Resume live'
              : 'Go live'}
        </Button>
        {filter && (
          <Button
            type="button"
            size="sm"
            variant="ghost"
            onClick={() => {
              setText('')
              setFilter('')
              if (!live) setMode('history')
            }}
          >
            Clear search
          </Button>
        )}
      </form>
      <fieldset className="flex flex-wrap items-center gap-1" aria-label="Filter loaded lines">
        <Button
          type="button"
          variant="ghost"
          size="sm"
          onClick={() => {
            setLevel(null)
            setField('')
          }}
        >
          All {rows.length}
        </Button>
        {(Object.keys(colors) as Level[]).map((key) => {
          const count = rows.filter((row) => row.level === key).length
          if (!count && key !== level) return null
          return (
            <button
              key={key}
              type="button"
              aria-pressed={key === level}
              onClick={() => setLevel(key === level ? null : key)}
              className={
                colors[key] + ' rounded px-2 py-1 text-xs font-medium uppercase aria-pressed:ring-1'
              }
            >
              {key} {count}
            </button>
          )
        })}
        <Input
          aria-label="Filter loaded lines by field or field=value"
          className="ml-auto w-60 max-w-full"
          type="search"
          autoComplete="off"
          maxLength={4096}
          placeholder="Loaded lines · key=value"
          value={field}
          onChange={(e) => setField(e.currentTarget.value)}
        />
      </fieldset>
      <div className="flex flex-wrap items-center gap-2 text-muted-foreground text-xs">
        <span role="status">
          {state === 'Live' ? '● Live · ~3s' : state} · {visible.length} of {rows.length} lines ·
          newest first
          {rows.length === limit && ' · latest 200 only'}
          {filter && (
            <>
              {' '}
              · contains <bdi className="break-all">{filter}</bdi>
            </>
          )}
        </span>
        {gap && <span>Results truncated or interrupted. Some lines may be missing.</span>}
        {(state === 'Ended' || state === 'Unavailable') && (
          <Button type="button" size="sm" variant="outline" onClick={() => retry((v) => v + 1)}>
            Reload
          </Button>
        )}
      </div>
      <section
        aria-label={title}
        className="max-h-96 min-h-32 overflow-auto rounded-md border bg-muted/30 p-3 font-mono text-xs"
      >
        {!visible.length &&
          (state === 'Live' || state === 'Paused') &&
          (rows.length
            ? 'No loaded lines match these filters.'
            : 'No matching lines in this range.')}
        {visible.map((row) => (
          <LogLine key={row.id} row={row} filter={filter} onField={setField} />
        ))}
      </section>
      {foot}
    </>
  )
}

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
      <bdi>{highlight(row.line, filter)}</bdi>
      {row.shortened && ' … [shortened]'}
    </>
  )
  const style = 'border-b border-subtle py-1 whitespace-pre-wrap break-all hover:bg-muted'
  if (!row.fields.length) return <div className={style}>{content}</div>
  return (
    <details className={style}>
      <summary className="cursor-pointer">{content}</summary>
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
