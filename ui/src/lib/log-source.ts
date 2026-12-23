/**
 * Which stream of the log store to read, by the label it carries: a container, a `stack` of several,
 * a systemd unit, a family of them (`units`, a pattern), or a file a stack ships beside its journal
 * (`job`).
 */
export type LogSource =
  | { container: string }
  | { stack: string }
  | { unit: string }
  | { units: string }
  | { job: string }

const KINDS = ['container', 'stack', 'unit', 'units', 'job'] as const
export type LogSearch = Partial<Record<(typeof KINDS)[number] | 'find', string>>

/** Its own name, as the log store files it. */
export const logName = (s: LogSource): string => String(Object.values(s)[0])

/** A stream as the query of the Logs page, and back. */
export const logSearch = (s: LogSource): LogSearch => ({ ...s })
export function sourceOf(search: LogSearch): LogSource | null {
  for (const k of KINDS) if (search[k] !== undefined) return { [k]: search[k] } as LogSource
  return null
}
export function readLogSearch(search: Record<string, unknown>): LogSearch {
  const out: LogSearch = {}
  for (const k of [...KINDS, 'find'] as const) {
    const v = search[k]
    if (typeof v === 'string' && v !== '' && v.length <= 200) out[k] = v
  }
  return out
}
