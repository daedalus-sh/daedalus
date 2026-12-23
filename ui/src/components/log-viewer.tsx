import { type ReactNode, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import type { LogSource } from '../lib/log-source'
import { HAS_SESSION, InBrowser } from './in-browser'
import { FindLines, LineFilters, LiveButton } from './log-viewer-bar'
import {
  type Entry,
  groupLogs,
  LEVELS,
  type Level,
  type Line,
  matchesField,
} from './log-viewer-format'
import { LogLine } from './log-viewer-row'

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
              (typeof entry.level !== 'string' || !Object.hasOwn(LEVELS, entry.level))) ||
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
const NOTICE = 'rounded-2xl bg-raised px-4.5 py-3.5 text-muted-foreground text-ui'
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
  const top = useRef(0)
  const [hidden, setHidden] = useState(() => document.hidden)
  useEffect(() => {
    const visibility = () => setHidden(document.hidden)
    document.addEventListener('visibilitychange', visibility)
    return () => document.removeEventListener('visibilitychange', visibility)
  }, [])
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
      <div className="flex flex-wrap items-center gap-3">
        <FindLines
          text={text}
          onText={setText}
          onFind={() => {
            if (!live) setMode('live')
            if (text === filter) retry((v) => v + 1)
            setFilter(text)
          }}
        />
        <LiveButton
          streaming={streaming}
          live={live}
          failed={failed}
          state={hidden ? 'Paused' : state}
          onToggle={() => {
            if (live) {
              setMode('freeze')
              setState('Paused')
            } else setMode('live')
          }}
          onRetry={() => retry((v) => v + 1)}
        />
      </div>
      <LineFilters
        rows={rows}
        shown={visible.length}
        level={level}
        onLevel={setLevel}
        field={field}
        onField={setField}
        filtered={level !== null || field !== '' || filter !== ''}
        onClear={() => {
          setLevel(null)
          setField('')
          setText('')
          setFilter('')
          if (filter !== '' && !live) setMode('live')
        }}
        onLatest={follow ? null : () => setFollow(true)}
      />
      {(gap || lines.length === limit) && (
        <p className="m-0 text-muted-foreground text-note">
          {lines.length === limit && `The newest ${limit} lines. `}
          {gap && 'Some earlier lines may be missing.'}
        </p>
      )}
      <section
        ref={viewport}
        onScroll={(e) => {
          const el = e.currentTarget
          const end = el.scrollHeight - el.scrollTop - el.clientHeight < 8
          // Only a scroll up stops following: text that reflows does not.
          if (follow && !end && el.scrollTop >= top.current) el.scrollTop = el.scrollHeight
          else setFollow(end)
          top.current = el.scrollTop
        }}
        aria-label={title}
        className="relative -mx-3 max-h-[min(36rem,70vh)] min-h-32 overflow-auto px-6 font-mono text-note"
      >
        {!visible.length &&
          (state === 'Live' || state === 'Paused') &&
          (rows.length
            ? 'No line matches these filters.'
            : filter
              ? 'No line matches in this time.'
              : streaming
                ? 'Nothing yet in this time. New lines show here.'
                : 'Nothing in this time.')}
        {visible.map((row) => (
          <LogLine key={row.id} row={row} filter={filter} onField={setField} />
        ))}
      </section>
      {foot}
    </>
  )
}
