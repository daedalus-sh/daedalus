/**
 * Which stream of the log store to read, by the label it carries: a container, a `stack` of several,
 * a systemd unit, a family of them (`units`, a pattern), or a file a stack ships beside its journal
 * (`job`). `home` is all of them at once.
 */
export type LogSource =
  | { home: true }
  | { container: string }
  | { stack: string }
  | { unit: string }
  | { units: string }
  | { job: string }
/** One of them, not all at once. */
export type Stream = Exclude<LogSource, { home: true }>

const KINDS = ['container', 'stack', 'unit', 'units', 'job'] as const
/** How far back a log is read. */
export const LOG_RANGES = [
  { value: '15m', label: '15 min' },
  { value: '1h', label: '1 hour' },
  { value: '24h', label: '1 day' },
  { value: '7d', label: '7 days' },
  { value: '30d', label: '30 days' },
] as const
export type LogRange = (typeof LOG_RANGES)[number]['value']
/** The address of the Logs page: which log, and what is looked at in it. */
export type LogSearch = Partial<Record<(typeof KINDS)[number] | 'find' | 'level', string>> & {
  range?: LogRange
  /** A part of the time, in seconds since 1970. */
  from?: number
  to?: number
}

/** Its own name, as the log store files it. */
export const logName = (s: LogSource): string =>
  'home' in s ? 'Whole home' : String(Object.values(s)[0])

/** A stream as the query of the Logs page, and back. */
export const logSearch = (s: LogSource): LogSearch => ('home' in s ? {} : { ...s })
export function sourceOf(search: LogSearch): Stream | null {
  for (const k of KINDS) if (search[k] !== undefined) return { [k]: search[k] } as Stream
  return null
}
export function readLogSearch(search: Record<string, unknown>): LogSearch {
  const out: LogSearch = {}
  for (const k of [...KINDS, 'find', 'level'] as const) {
    const v = search[k]
    if (typeof v === 'string' && v !== '' && v.length <= 200) out[k] = v
  }
  const range = LOG_RANGES.find((r) => r.value === search.range)?.value
  if (range !== undefined) out.range = range
  const [from, to] = [Number(search.from), Number(search.to)]
  if (Number.isSafeInteger(from) && Number.isSafeInteger(to) && from > 0 && to > from) {
    out.from = from
    out.to = to
  }
  return out
}
