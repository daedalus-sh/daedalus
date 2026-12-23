import type { Counts } from './log-counts'
import type { Level, Row } from './log-format'

// What one line says, in words: its message, the web request in it, and which lines are the same.

/** The levels to choose from, each with the store's own names for it. */
export const LEVEL_PICKS = [
  { id: 'error', label: 'Error', levels: ['error', 'fatal'], dot: 'bad' },
  { id: 'warn', label: 'Warning', levels: ['warn'], dot: 'warn' },
  { id: 'info', label: 'Info', levels: ['info', 'notice'], dot: 'off' },
  { id: 'debug', label: 'Debug', levels: ['debug', 'trace'], dot: 'off' },
] as const
export type LevelPick = (typeof LEVEL_PICKS)[number]['id']
export const levelsOf = (picks: readonly LevelPick[]): Level[] =>
  LEVEL_PICKS.filter((l) => picks.includes(l.id)).flatMap((l) => [...l.levels])
export const pickOf = (level: Level): LevelPick | null =>
  LEVEL_PICKS.find((l) => (l.levels as readonly Level[]).includes(level))?.id ?? null

const field = (r: Pick<Row, 'fields'>, name: RegExp): string | undefined =>
  r.fields.find(([k]) => name.test(k))?.[1]

/** A web request, where the line tells of one. */
export type Asked = {
  method: string
  path: string | null
  status: number | null
  took: string | null
}
const METHOD = /\b(GET|POST|PUT|PATCH|DELETE|HEAD|OPTIONS|PROPFIND|PROPPATCH|REPORT|MKCOL|MOVE)\b/
const REQUEST = new RegExp(
  `${METHOD.source} "?(\\S+?)"?(?: HTTP/[\\d.]+"?)?(?:[ :→-]+|\\s+status=)([1-5]\\d\\d)\\b(?: in ([\\d.]+ ?(?:ms|s))\\b)?`,
)
export function askedOf(r: Pick<Row, 'fields' | 'line'>): Asked | null {
  const method = field(r, /^(method|RequestMethod|http_?method|verb)$/i)
  if (method !== undefined && METHOD.test(method)) {
    const status = Number(field(r, /^(status|DownstreamStatus|status_?code|code)$/i))
    const host = field(r, /^RequestHost$/) ?? ''
    const path = field(r, /^(RequestPath|path|uri|url)$/i)
    const nanos = Number(field(r, /^Duration$/))
    return {
      method,
      path: path === undefined ? null : host + path,
      status: status >= 100 && status < 600 ? status : null,
      took: nanos > 0 ? `${String(Math.round(nanos / 1e6))} ms` : null,
    }
  }
  const m = REQUEST.exec(r.line)
  if (m === null || m[1] === undefined) return null
  return { method: m[1], path: m[2] ?? null, status: Number(m[3]), took: m[4] ?? null }
}

const RECORD = /^\s*[[{]/
/** The line as it is read: a record's own message, or the request it is about. */
export function sayOf(r: Pick<Row, 'fields' | 'line'>): string {
  const said = field(r, /^(msg|message)$/i)
  if (said !== undefined && said.trim() !== '') {
    const why = field(r, /^(err|error)$/i)
    return why === undefined || said.includes(why) ? said : `${said}: ${why}`
  }
  if (!RECORD.test(r.line)) return r.line.trim()
  const a = askedOf(r)
  if (a !== null)
    return [a.method, a.path, a.status, a.took === null ? null : `in ${a.took}`]
      .filter((x) => x !== null)
      .join(' ')
  return r.line.replace(/\s+/g, ' ').trim()
}

const GONE = '…'
/** What a line says without what changes from one to the next: numbers, ids and times. */
export const likeOf = (say: string): string =>
  say
    .replace(/\b\d{4}-\d\d-\d\d[T ][\d:.,]+(?:Z|[+-]\d\d:?\d\d)?/g, GONE)
    .replace(/\b(?=[0-9a-f-]*\d)[0-9a-f]{4,}(?:-[0-9a-f]{4,})*\b/gi, GONE)
    .replace(/\d+(?:[.,:]\d+)*/g, GONE)
    .slice(0, 240)

/** The longest part that stays the same: looking for it finds the ones like it. */
export const partOf = (say: string): string =>
  likeOf(say)
    .split(GONE)
    .map((s) => s.trim())
    .reduce((a, b) => (b.length > a.length ? b : a), '')
    .slice(0, 200)

export type Told = Row & { say: string; like: string; asked: Asked | null }
export const told = (r: Row): Told => {
  const say = sayOf(r)
  return {
    ...r,
    say,
    asked: askedOf(r),
    like: `${JSON.stringify(r.source ?? null)} ${likeOf(say)}`,
  }
}

export type Folded = { row: Told; times: number }
/** The same line again and again is one row with how often. */
export function folded(rows: readonly Told[]): Folded[] {
  const out: Folded[] = []
  for (const row of rows) {
    const last = out.at(-1)
    if (last !== undefined && last.row.like === row.like && last.row.say === row.say) last.times++
    else out.push({ row, times: 1 })
  }
  return out
}

export type Repeat = { like: string; row: Told; times: number; first: number; last: number }
/** The kinds of line there are, the most told first; `rows` are newest first. */
export function repeats(rows: readonly Told[]): Repeat[] {
  const found = new Map<string, Repeat>()
  for (const row of rows) {
    const at = secondsOf(row.atNs)
    const was = found.get(row.like)
    if (was === undefined)
      found.set(row.like, { like: row.like, row, times: 1, first: at, last: at })
    else {
      was.times++
      was.first = Math.min(was.first, at)
      was.last = Math.max(was.last, at)
    }
  }
  return [...found.values()].sort((a, b) => b.times - a.times)
}

export const secondsOf = (atNs: string): number => Number(BigInt(atNs) / 1_000_000n) / 1000

/** One thing asked of the lines that are here: only these, or not these. */
export type Pick1 = { key: string; value: string; not: boolean }
export const partValue = (r: Told, key: string): string | null => {
  if (key === 'answer')
    return r.asked?.status == null ? null : `${String(Math.floor(r.asked.status / 100))}xx`
  if (key === 'asked') return r.asked?.method ?? null
  return r.fields.find(([k]) => k === key)?.[1] ?? null
}
export const passes = (r: Told, picks: readonly Pick1[]): boolean => {
  const only = new Map<string, boolean>()
  for (const p of picks) {
    const is = partValue(r, p.key) === p.value
    if (p.not && is) return false
    if (!p.not) only.set(p.key, only.get(p.key) === true || is)
  }
  return [...only.values()].every(Boolean)
}

/** How many of each, the most first. */
export function tally(rows: readonly Told[], key: string): [string, number][] {
  const n = new Map<string, number>()
  for (const r of rows) {
    const v = partValue(r, key)
    if (v !== null) n.set(v, (n.get(v) ?? 0) + 1)
  }
  return [...n].sort((a, b) => b[1] - a[1])
}

export type Bar = { from: number; to: number; all: number; error: number; warn: number }
export function barsOf(c: Counts): Bar[] {
  const n = Math.max(0, ...Object.values(c.levels).map((l) => l.length))
  return Array.from({ length: n }, (_, i) => ({
    from: c.from + i * c.step,
    to: Math.min(c.to, c.from + (i + 1) * c.step),
    all: Object.values(c.levels).reduce((a, l) => a + (l[i] ?? 0), 0),
    error: c.levels.error?.[i] ?? 0,
    warn: c.levels.warn?.[i] ?? 0,
  }))
}
