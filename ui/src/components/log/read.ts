import { useCallback, useEffect, useRef, useState } from 'react'
import {
  askBody,
  type Counts,
  canReadLogs,
  countLines,
  LOG_REQUEST,
  type LogAsk,
} from '../../lib/log-counts'
import { type Entry, LEVELS, type Line } from '../../lib/log-format'
import { secondsOf } from '../../lib/log-lines'
import { useWait } from '../together'

/** Lines in one answer. */
const PAGE = 200
/** What a live log keeps on the page. */
const KEEP = 1000

/** Reads the answer of the log reader: a page of lines, then for a live one a page each few seconds. */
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
        if (typeof gap !== 'boolean' || !Array.isArray(rows) || rows.length > PAGE)
          throw new Error('Invalid page')
        const entries = rows.map((row) => {
          if (!first && row.sequence !== ++sequence) throw new Error('Interrupted stream')
          return entryOf(first ? row : row.entry)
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

function entryOf(e: Entry): Entry {
  if (
    typeof e.atNs !== 'string' ||
    !/^\d{1,20}$/.test(e.atNs) ||
    (e.level !== undefined && (typeof e.level !== 'string' || !Object.hasOwn(LEVELS, e.level))) ||
    typeof e.line !== 'string' ||
    e.line.length > 4096 ||
    typeof e.shortened !== 'boolean'
  )
    throw new Error('Invalid entry')
  return e
}

async function ask(a: LogAsk, live: boolean, signal: AbortSignal): Promise<Response | null> {
  if (!canReadLogs()) return null
  const res = await fetch('/api/log-viewer', { ...LOG_REQUEST, signal, body: askBody(a, { live }) })
  if (res.status === 404) return null
  if (!res.ok || !res.body || !res.headers.get('content-type')?.startsWith('application/x-ndjson'))
    throw new Error('Unavailable')
  return res
}

const SPAN: Record<string, number> = {
  '15m': 900,
  '1h': 3600,
  '24h': 86_400,
  '7d': 604_800,
  '30d': 2_592_000,
}
let ids = 0
const numbered = (entries: readonly Entry[]): Line[] => entries.map((e) => ({ ...e, id: ++ids }))
const same = (e: Entry) => `${e.atNs} ${JSON.stringify(e.source ?? null)} ${e.line}`

export type Lines = {
  /** Oldest first. */
  lines: Line[]
  state: 'reading' | 'ready' | 'live' | 'failed' | 'unlisted'
  /** Lines before the first one here: there are some, there are none, or they are being read. */
  before: 'some' | 'none' | 'reading'
  /** The live log went faster than it could be read. */
  gap: boolean
  older: () => void
  again: () => void
}

/** The newest lines of what is asked, and the older ones on demand. Live, new ones keep coming. */
export function useLines(a: LogAsk, live: boolean): Lines {
  const [lines, setLines] = useState<Line[]>([])
  const [state, setState] = useState<Lines['state']>('reading')
  const [before, setBefore] = useState<Lines['before']>('none')
  const [gap, setGap] = useState(false)
  const [attempt, again] = useState(0)
  useWait(state === 'reading')
  const [hidden, setHidden] = useState(() => document.hidden)
  const more = useRef<AbortController | null>(null)
  useEffect(() => {
    const seen = () => setHidden(document.hidden)
    document.addEventListener('visibilitychange', seen)
    return () => document.removeEventListener('visibilitychange', seen)
  }, [])
  const key = JSON.stringify(a)
  const paused = live && hidden
  // biome-ignore lint/correctness/useExhaustiveDependencies: `attempt` asks once more.
  useEffect(() => {
    if (paused) return
    const abort = new AbortController()
    more.current?.abort()
    setState('reading')
    setGap(false)
    async function run() {
      const res = await ask(JSON.parse(key), live, abort.signal)
      if (abort.signal.aborted) return
      if (res?.body == null) {
        setLines([])
        setState('unlisted')
        return
      }
      let first = true
      await readPages(res.body, (entries, missing) => {
        if (abort.signal.aborted) return
        const next = numbered(entries)
        if (first) {
          setLines(next)
          setBefore(missing || next.length === PAGE ? 'some' : 'none')
        } else if (next.length > 0) setLines((was) => [...was, ...next].slice(-KEEP))
        if (!first && missing) setGap(true)
        first = false
        setState(live ? 'live' : 'ready')
      })
      // The server ends a live read after a while: it is asked again.
      if (live && !abort.signal.aborted) again((n) => n + 1)
    }
    run().catch(() => {
      if (abort.signal.aborted) return
      setLines([])
      setState('failed')
    })
    return () => abort.abort()
  }, [key, live, paused, attempt])

  const first = lines[0]
  const older = useCallback(() => {
    if (first === undefined || before !== 'some') return
    const abort = new AbortController()
    more.current = abort
    setBefore('reading')
    const read = async (to: number): Promise<Line[]> => {
      const asked = JSON.parse(key) as LogAsk
      const from =
        asked.between?.[0] ?? Math.floor(Date.now() / 1000) - (SPAN[asked.window] ?? 3600)
      if (to <= from) return []
      const res = await ask({ ...asked, between: [from, to] }, false, abort.signal)
      let got: Entry[] = []
      if (res?.body != null) await readPages(res.body, (entries) => (got = entries))
      const have = new Set(lines.slice(0, PAGE).map(same))
      return numbered(got.filter((e) => !have.has(same(e))))
    }
    const at = Math.floor(secondsOf(first.atNs))
    read(at + 1)
      // A second fuller than a page would give the same lines for ever.
      .then((got) => (got.length > 0 ? got : read(at)))
      .then((got) => {
        if (abort.signal.aborted) return
        setLines((was) => [...got, ...was])
        setBefore(got.length > 0 ? 'some' : 'none')
      })
      .catch(() => {
        if (!abort.signal.aborted) setBefore('some')
      })
  }, [first, before, key, lines])
  return { lines, state, before, gap, older, again: () => again((n) => n + 1) }
}

/** How many lines there are of what is asked; 'failed' where that is too much to count. */
export function useCounts(a: LogAsk, live: boolean): Counts | 'failed' | null {
  const [counts, set] = useState<Counts | 'failed' | null>(null)
  useWait(counts === null)
  const key = JSON.stringify(a)
  useEffect(() => {
    const abort = new AbortController()
    const read = () =>
      countLines(JSON.parse(key), abort.signal)
        .then((c) => !abort.signal.aborted && set(c ?? 'failed'))
        .catch(() => !abort.signal.aborted && set('failed'))
    void read()
    const timer = live ? setInterval(() => !document.hidden && void read(), 30_000) : undefined
    return () => {
      abort.abort()
      clearInterval(timer)
    }
  }, [key, live])
  return counts
}
