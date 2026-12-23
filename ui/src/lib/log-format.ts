import JSON5 from 'json5'
import type { Stream } from './log-source'
// Presentation only. Both the original line and every field come from the
// same redacted, size-limited response. Never interpret markup or terminal codes.
/** Each level's word and its dot; an ordinary one has a hollow dot in the filter and none on a line. */
export const LEVELS = {
  fatal: { label: 'Fatal', dot: 'bg-danger' },
  error: { label: 'Error', dot: 'bg-danger' },
  warn: { label: 'Warning', dot: 'bg-warning' },
  notice: { label: 'Notice', dot: null },
  info: { label: 'Info', dot: null },
  debug: { label: 'Debug', dot: null },
  trace: { label: 'Trace', dot: null },
  other: { label: 'No level', dot: null },
} as const
export type Level = keyof typeof LEVELS
type Field = [string, string]
function severity(raw?: string): Level {
  const level = raw?.toLowerCase()
  if (level === 'warning') return 'warn'
  if (level === 'err') return 'error'
  if (level === 'panic' || level === 'critical') return 'fatal'
  if (level && Object.hasOwn(LEVELS, level)) return level as Level
  return 'other'
}
// Node also prints object literals with unquoted keys and single quotes.
// Parse as data only. Retain the original text for exact display and copying.
function objectFields(line: string): Field[] | null {
  try {
    const record = JSON5.parse(line)
    if (record === null || typeof record !== 'object') return null
    return Object.entries(record)
      .slice(0, 64)
      .map(([key, value]) => [key, typeof value === 'string' ? value : JSON.stringify(value)])
  } catch {
    return null
  }
}
export function fieldsOf(line: string): Field[] {
  if (line.startsWith('{') || line.startsWith('[')) return objectFields(line) ?? []
  const fields: Field[] = []
  const pattern = /(?:^|\s)([A-Za-z_][\w.-]{0,63})=("(?:[^"\\]|\\.)*"|[^\s"][^\s]*)(?=\s|$)/g
  for (const match of line.matchAll(pattern)) {
    if (!match[1] || !match[2]) continue
    let value = match[2]
    if (value.startsWith('"')) {
      try {
        value = JSON.parse(value)
      } catch {
        continue
      }
    }
    fields.push([match[1], value])
    if (fields.length === 64) break
  }
  return fields
}
export function parseLog(line: string, label?: string, fields = fieldsOf(line.trimStart())) {
  let level = severity(label)
  if (level === 'other')
    level = severity(fields.find(([k]) => /^(level|lvl|severity|log\.level)$/i.test(k))?.[1])
  if (level === 'other')
    level = severity(/^\s*(?:\d{4}-\d\d-\d\d[T ][\d:.,Z+-]+\s+)?\[?([a-z]+)\b/i.exec(line)?.[1])
  return { fields, level }
}
export function matchesField(fields: Field[], query: string) {
  const at = query.indexOf('=')
  return (
    !query ||
    fields.some(([key, value]) =>
      at < 0 ? key === query : key === query.slice(0, at) && value === query.slice(at + 1),
    )
  )
}

export type Entry = {
  atNs: string
  line: string
  shortened: boolean
  level?: string
  /** Which log it is from, in a read of every one. */
  source?: Stream
}
export type Line = Entry & { id: number }
export type Row = Line & ReturnType<typeof parseLog> & { lineCount?: number }

// Rust sends history and tail in chronological order. Keep raw lines across
// batches so a closing brace in the next batch can finish an earlier record.
export function groupLogs(lines: Line[]): Row[] {
  const rows: Row[] = []
  for (let i = 0; i < lines.length; i++) {
    const first = lines[i]
    if (!first) continue
    let grouped = false
    const opener = first.line.trim()
    if (!first.shortened && (opener === '{' || opener === '[')) {
      const end = opener === '{' ? '}' : ']'
      const until = BigInt(first.atNs) + 250_000_000n
      let raw = first.line
      for (let j = i + 1; j < Math.min(lines.length, i + 64); j++) {
        const next = lines[j]
        if (
          !next ||
          next.shortened ||
          BigInt(next.atNs) > until ||
          raw.length + next.line.length + 1 > 16384
        )
          break
        raw += '\n' + next.line
        if (next.line.trim() !== end) continue
        const fields = objectFields(raw)
        if (!fields) continue
        const parsed = parseLog(raw, first.level, fields)
        if (parsed.level === 'other') {
          const known = new Set(
            lines
              .slice(i, j + 1)
              .map((l) => severity(l.level))
              .filter((l) => l !== 'other'),
          )
          if (known.size === 1) parsed.level = [...known][0] ?? 'other'
        }
        rows.push({ ...first, ...parsed, line: raw, lineCount: j - i + 1 })
        grouped = true
        i = j
        break
      }
    }
    if (!grouped) rows.push({ ...first, ...parseLog(first.line, first.level) })
  }
  return rows
}
