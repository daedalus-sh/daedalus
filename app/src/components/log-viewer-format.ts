// Presentation only. Both the original line and every field come from the
// same redacted, size-limited response. Never interpret markup or terminal codes.
export const colors = {
  fatal: 'text-danger bg-danger/15',
  error: 'text-danger bg-danger/10',
  warn: 'text-warning bg-warning/10',
  notice: 'text-success bg-success/10',
  info: 'text-info bg-info/10',
  debug: 'text-subdued bg-muted',
  trace: 'text-muted-foreground bg-muted',
  other: 'text-muted-foreground',
}
export type Level = keyof typeof colors
type Field = [string, string]
function severity(raw?: string): Level {
  const level = raw?.toLowerCase()
  if (level === 'warning') return 'warn'
  if (level === 'err') return 'error'
  if (level === 'panic' || level === 'critical') return 'fatal'
  if (level && Object.hasOwn(colors, level)) return level as Level
  return 'other'
}
function fieldsOf(line: string): Field[] {
  if (line.startsWith('{')) {
    try {
      return Object.entries(JSON.parse(line))
        .slice(0, 64)
        .map(([key, value]) => [key, typeof value === 'string' ? value : JSON.stringify(value)])
    } catch {
      return []
    }
  }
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
export function parseLog(line: string, label?: string) {
  const fields = fieldsOf(line.trimStart())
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
