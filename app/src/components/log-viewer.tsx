import { type ReactNode, useEffect, useState } from 'react'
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
type Entry = { atNs: string; line: string; shortened: boolean }
type Row = Entry & { id: number }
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
  const [live, setLive] = useState(false)
  const [attempt, retry] = useState(0)
  const [rows, setRows] = useState<Row[]>([])
  const [state, setState] = useState<State>('Loading…')
  const [gap, setGap] = useState(false)
  const target = JSON.stringify(source)
  useEffect(() => {
    const abort = new AbortController()
    let counter = 0
    setRows([])
    setGap(attempt > 0)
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
        const next = entries.map((entry) => ({ ...entry, id: ++counter })).reverse()
        if (missing || counter > limit) setGap(true)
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
  }, [target, range, filter, live, attempt])
  if (state === 'Frame') return <>{children}</>
  return (
    <>
      <form
        className="flex flex-wrap items-center gap-2"
        onSubmit={(e) => {
          e.preventDefault()
          setFilter(text)
        }}
      >
        <Input
          aria-label="Search log text"
          className="min-w-32 flex-1"
          type="search"
          autoComplete="off"
          maxLength={200}
          placeholder="Find exact text"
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
          onClick={() => setLive((v) => !v)}
        >
          {live ? 'Stop live' : 'Go live'}
        </Button>
      </form>
      <div className="flex flex-wrap items-center gap-2 text-muted-foreground text-xs">
        <span role="status">
          {state} · {rows.length} lines · newest first
        </span>
        {gap && <span>Some lines may be missing.</span>}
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
        {!rows.length &&
          (state === 'Live' || state === 'Paused') &&
          'No matching lines in this range.'}
        {rows.map((row) => (
          <div key={row.id} className="whitespace-pre-wrap break-all py-0.5">
            <time className="mr-3 text-muted-foreground">
              {new Date(Number(BigInt(row.atNs) / 1000000n)).toLocaleString()}
            </time>
            <bdi>{row.line}</bdi>
            {row.shortened && ' … [shortened]'}
          </div>
        ))}
      </section>
      {foot}
    </>
  )
}
