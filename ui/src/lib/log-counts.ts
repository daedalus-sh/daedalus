import { client } from './client'
import type { LogSource } from './log-source'

/** How many lines there are: over the time in bars, and by where they come from. */
export type Counts = {
  /** Unix seconds. */
  from: number
  to: number
  /** Seconds in a bar. */
  step: number
  levels: Partial<Record<CountLevel, number[]>>
  /** The loudest first. */
  sources: { source: LogSource; lines: number; errors: number; warnings: number }[]
  /** Lines of the logs that are not shown here. */
  hidden: number
}
export type CountLevel = 'error' | 'warn' | 'info' | 'debug' | 'other'

/** What a read of the log asks for; the lines and their count ask the same. */
export type LogAsk = {
  source: LogSource
  window: string
  filter: string
  between?: [from: number, to: number] | null
  levels?: readonly string[]
}

/** The body of a request to the log reader. */
export const askBody = (a: LogAsk, more: { live: boolean; count?: boolean }): string =>
  JSON.stringify({
    source: a.source,
    window: a.window,
    filter: a.filter,
    ...(a.between == null ? {} : { between: a.between }),
    ...(a.levels === undefined || a.levels.length === 0 ? {} : { levels: a.levels }),
    ...more,
  })

export const LOG_REQUEST = {
  method: 'POST',
  mode: 'same-origin',
  credentials: 'same-origin',
  redirect: 'error',
  cache: 'no-store',
  headers: { 'content-type': 'application/json' },
} as const

/** In a browser, and the server said at sign-in that it has the reader. */
export const canReadLogs = (): boolean =>
  client.signOut !== null && document.documentElement.dataset.logViewer === '1'

/** Why the logs do not open: a key that may not read them, or a server that keeps none. */
export const whyNoLogs = (): string =>
  document.documentElement.dataset.logViewer === '0'
    ? 'This key cannot read logs. Sign in to read them.'
    : 'This server does not have a log to read.'

/** Null where the log is not read: outside the browser, or a server without the reader. */
export async function countLines(ask: LogAsk, signal?: AbortSignal): Promise<Counts | null> {
  if (!canReadLogs()) return null
  const res = await fetch('/api/log-viewer', {
    ...LOG_REQUEST,
    ...(signal === undefined ? {} : { signal }),
    body: askBody(ask, { live: false, count: true }),
  })
  if (res.status === 404) return null
  if (!res.ok) throw new Error('Unavailable')
  return (await res.json()) as Counts
}

export const sum = (ns: readonly number[] | undefined): number =>
  (ns ?? []).reduce((a, b) => a + b, 0)
