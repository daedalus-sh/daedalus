import { ArrowDown, Check, Pause, Play, RotateCw } from 'lucide-react'
import { type ReactNode, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import type { LogSource } from '../lib/log-source'
import { HAS_SESSION, InBrowser } from './in-browser'
import {
  colors,
  type Entry,
  groupLogs,
  type Level,
  type Line,
  matchesField,
} from './log-viewer-format'
import { LogLine } from './log-viewer-row'
import { Button } from './ui/button'
import { Input } from './ui/input'

type Props = {
  source: LogSource
  window: string
  title: string
  foot?: ReactNode
  /** What to look for from the start. */
  find?: string
}
type State = 'Loading…' | 'Live' | 'Paused' | 'Unavailable' | 'Ended' | 'Unlisted'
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

// What the viewer says instead of lines: a host without the reader, or a
// stream outside the applied sources (Search still opens it in Grafana).
const NOTICE = 'rounded-xl border border-hairline px-4 py-3 text-muted-foreground text-xs'
export function LogViewer(props: Props) {
  if (typeof document === 'undefined') return null
  if (!HAS_SESSION)
    return (
      <InBrowser path={window.location.pathname + window.location.search}>
        Live logs open in the browser.
      </InBrowser>
    )
  if (!document.documentElement.hasAttribute('data-log-viewer'))
    return <p className={NOTICE}>This host has no log reader.</p>
  return <Viewer {...props} />
}
function Viewer({ source, window: range, title, foot, find = '' }: Props) {
  const [text, setText] = useState(find)
  const [filter, setFilter] = useState(find)
  const [mode, setMode] = useState<'history' | 'live' | 'freeze'>('live')
  const live = mode === 'live'
  const [level, setLevel] = useState<Level | null>(null)
  const [field, setField] = useState('')
  const [attempt, retry] = useState(0)
  const [lines, setLines] = useState<Line[]>([])
  const rows = useMemo(() => groupLogs(lines), [lines])
  const viewport = useRef<HTMLElement>(null)
  const [follow, setFollow] = useState(true)
  const [hidden, setHidden] = useState(() => document.hidden)
  useEffect(() => {
    const visibility = () => setHidden(document.hidden)
    document.addEventListener('visibilitychange', visibility)
    return () => document.removeEventListener('visibilitychange', visibility)
  }, [])
  const name = String(Object.values(source)[0])
  const zone = Intl.DateTimeFormat().resolvedOptions().timeZone
  const [state, setState] = useState<State>('Loading…')
  const [gap, setGap] = useState(false)
  const target = JSON.stringify(source)
  useEffect(() => {
    if (mode === 'freeze') return
    if (hidden) return
    const abort = new AbortController()
    setFollow(true)
    let counter = attempt * limit
    setLines([])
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
        setState('Unlisted')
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
        const next = entries.map((entry) => ({ ...entry, id: ++counter }))
        if (missing) setGap(true)
        if (next.length) setLines((prev) => [...prev, ...next].slice(-limit))
        setState(live ? 'Live' : 'Paused')
      })
      if (live && !abort.signal.aborted) {
        setGap(true)
        setLines([])
        setState('Ended')
      }
    }
    void run().catch(() => {
      if (!abort.signal.aborted) {
        setLines([])
        setState('Unavailable')
      }
    })
    return () => abort.abort()
  }, [target, range, filter, live, attempt, mode, hidden])
  const visible = rows.filter(
    (row) => (!level || row.level === level) && matchesField(row.fields, field),
  )
  const failed = state === 'Unavailable' || state === 'Ended'
  const streaming = state === 'Live' && !hidden
  const last = visible.at(-1)?.id
  useLayoutEffect(() => {
    const el = viewport.current
    if (el && follow && last !== undefined && state !== 'Loading…') el.scrollTop = el.scrollHeight
  }, [last, follow, state])
  if (state === 'Unlisted')
    return <p className={NOTICE}>This stream is not in the viewer. Search opens it in Grafana.</p>
  return (
    <>
      <div className="flex flex-wrap items-center gap-2 text-xs">
        <span role="status" className="inline-flex items-center gap-2 font-medium">
          <span
            aria-hidden="true"
            className={
              streaming
                ? 'size-2 rounded-full bg-success motion-safe:animate-pulse'
                : 'size-2 rounded-full bg-muted-foreground'
            }
          />
          {hidden ? 'Paused' : state}
        </span>
        {failed ? (
          <Button type="button" size="sm" variant="outline" onClick={() => retry((v) => v + 1)}>
            <RotateCw />
            Retry
          </Button>
        ) : (
          <Button
            type="button"
            size="sm"
            variant="outline"
            disabled={state === 'Loading…'}
            onClick={() => {
              if (live) {
                setMode('freeze')
                setState('Paused')
              } else setMode('live')
            }}
          >
            {live ? (
              <>
                <Pause />
                Pause
              </>
            ) : (
              <>
                <Play />
                Resume live
              </>
            )}
          </Button>
        )}
        {streaming && <span className="text-muted-foreground">Updates every ~3s</span>}
        <span className="ml-auto break-all text-muted-foreground">
          <bdi>{name}</bdi> · {zone}
        </span>
      </div>
      <form
        className="flex flex-wrap items-center gap-2"
        onSubmit={(e) => {
          e.preventDefault()
          if (!live) setMode('live')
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
        {filter && (
          <Button
            type="button"
            size="sm"
            variant="ghost"
            onClick={() => {
              setText('')
              setFilter('')
              if (!live) setMode('live')
            }}
          >
            Clear search
          </Button>
        )}
      </form>
      <fieldset className="flex flex-wrap items-center gap-1" aria-label="Filter loaded lines">
        {([null, ...Object.keys(colors)] as (Level | null)[]).map((key) => {
          const count = key ? rows.filter((row) => row.level === key).length : rows.length
          const selected = level === key
          if (key && !count && !selected) return null
          return (
            <Button
              key={key ?? 'all'}
              type="button"
              size="sm"
              aria-pressed={selected}
              variant={selected ? 'default' : 'ghost'}
              onClick={() => setLevel(selected ? null : key)}
            >
              {selected && <Check className="size-3.5" aria-hidden="true" />}
              {key ? key.toUpperCase() : 'All'} <span className="tabular-nums">{count}</span>
            </Button>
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
        <span>
          {visible.length} of {rows.length} events · newest at bottom
          {lines.length === limit && ' · last 200 lines'}
          {filter && (
            <>
              {' '}
              · contains <bdi className="break-all">{filter}</bdi>
            </>
          )}
        </span>
        {gap && <span>Some earlier lines may be missing.</span>}
        {!follow && (
          <Button
            type="button"
            size="sm"
            className="ml-auto"
            variant="outline"
            onClick={() => setFollow(true)}
          >
            <ArrowDown />
            Jump to latest
          </Button>
        )}
      </div>
      <section
        ref={viewport}
        onScroll={(e) => {
          const el = e.currentTarget
          setFollow(el.scrollHeight - el.scrollTop - el.clientHeight < 8)
        }}
        aria-label={title}
        className="max-h-96 min-h-32 overflow-auto rounded-md border bg-muted/30 p-3 font-mono text-xs"
      >
        {!visible.length &&
          (state === 'Live' || state === 'Paused') &&
          (rows.length
            ? 'No loaded lines match these filters.'
            : filter
              ? 'No matching lines in this range.'
              : streaming
                ? 'No lines in this range. Listening for new logs…'
                : 'No lines in this range.')}
        {visible.map((row) => (
          <LogLine key={row.id} row={row} filter={filter} onField={setField} />
        ))}
      </section>
      {foot}
    </>
  )
}
