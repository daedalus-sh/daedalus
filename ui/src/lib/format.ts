// Value formatting, pure and client-safe — components import it too.
//
// The category loaders format on the server, where the number is read: the
// unit is part of what a source means — `myspeed_download` is Mbps,
// `container_memory_usage_bytes` is bytes, a Jellyfin tick is 100ns — and the
// component that renders a number has no way to know which.
//
// Every helper takes null/undefined and renders an em dash, because "could not
// read this" is a real and common state on a page that talks to thirty
// services, and it must never look like a zero.

export const DASH = '—'

export function num(v: number | null | undefined, digits = 0): string {
  if (v === null || v === undefined || !Number.isFinite(v)) return DASH
  return v.toLocaleString('en-US', { maximumFractionDigits: digits })
}

/**
 * A count, shortened — `976,228` → `976k`.
 *
 * For places where the figure is a sense of scale rather than a quantity: a
 * collapsed summary row, a chip, an axis label. Anywhere the exact number is
 * the point, use `num`, which is why this is a separate function rather than
 * an option on it — the choice is about what the reader is being asked to do
 * with the number, not about how wide the column is.
 */
export function compact(v: number | null | undefined): string {
  if (v === null || v === undefined || !Number.isFinite(v)) return DASH
  const abs = Math.abs(v)
  if (abs >= 1e9) return `${(v / 1e9).toFixed(abs >= 1e10 ? 0 : 1)}B`
  if (abs >= 1e6) return `${(v / 1e6).toFixed(abs >= 1e7 ? 0 : 1)}M`
  if (abs >= 1_000) return `${(v / 1e3).toFixed(0)}k`
  return num(v)
}

export function bytes(v: number | null | undefined): string {
  if (v === null || v === undefined || !Number.isFinite(v)) return DASH
  const units = ['B', 'KB', 'MB', 'GB', 'TB', 'PB']
  let n = v
  let u = 0
  while (n >= 1024 && u < units.length - 1) {
    n /= 1024
    u++
  }
  return `${n.toFixed(n >= 10 || u === 0 ? 0 : 1)} ${units[u] ?? 'B'}`
}

export function rate(v: number | null | undefined): string {
  return v === null || v === undefined || !Number.isFinite(v) ? DASH : `${bytes(v)}/s`
}

export function text(v: string | null | undefined): string {
  return v === null || v === undefined || v === '' ? DASH : v
}

export function pct(v: number | null | undefined, digits = 0): string {
  if (v === null || v === undefined || !Number.isFinite(v)) return DASH
  return `${v.toFixed(digits)}%`
}

/**
 * A duration as the largest unit that still says something true.
 *
 * Deliberately one unit, not two: "3h 42m" is a measurement, "3h" is a glance,
 * and every caller here is a glance. The exception is the sub-minute range,
 * where "0h" would be actively wrong and "just now" is what a person means.
 */
export function since(seconds: number | null | undefined): string {
  if (seconds === null || seconds === undefined || !Number.isFinite(seconds)) return DASH
  return seconds < 45 ? 'just now' : `${span(Math.max(60, seconds))} ago`
}

/** How far back a chart starts: `24 hours ago`, and under two hours in minutes. */
export function hoursAgo(hours: number): string {
  if (hours >= 2) return `${String(Math.round(hours))} hours ago`
  return `${String(Math.max(1, Math.round(hours * 60)))} min ago`
}

/** A length in one unit, as it is said: `40 s`, `19 min`, `16 h`, `6 days`, `3 years`. */
function span(seconds: number): string {
  if (seconds < 60) return `${String(Math.round(seconds))} s`
  if (seconds < 5400) return `${String(Math.round(seconds / 60))} min`
  if (seconds < 172800) return `${String(Math.round(seconds / 3600))} h`
  if (seconds < 63072000) return `${String(Math.round(seconds / 86400))} days`
  return `${String(Math.round(seconds / 31536000))} years`
}

/**
 * A latency, in whichever unit keeps it readable.
 *
 * Three ranges rather than one because these span five orders of magnitude on a
 * single panel: the gateway's own overhead is ~10 ms, and a 12B model answering
 * a 30k-token prompt after a cold load is minutes. Any one unit makes one end
 * of that unreadable — "0.01 s" and "145000 ms" are both technically the value
 * and neither is the answer.
 */
export function ms(v: number | null | undefined): string {
  if (v === null || v === undefined || !Number.isFinite(v)) return DASH
  if (v < 1000) return `${v.toFixed(0)} ms`
  if (v < 60_000) return `${(v / 1000).toFixed(1)} s`
  const total = Math.round(v / 1000)
  return `${String(Math.floor(total / 60))} min ${String(total % 60)} s`
}

/**
 * A length of time that is not a distance from now.
 *
 * `since` places a moment in the past and says "ago"; this measures a span —
 * how long a scrub took, how far a replica trails its source, how long the box
 * has been up. Same one-unit rule, because every caller is a glance.
 */
export function duration(seconds: number | null | undefined): string {
  if (seconds === null || seconds === undefined || !Number.isFinite(seconds)) return DASH
  return span(seconds)
}

/**
 * How long ago an ISO moment was, as `since` says it — or the string itself
 * when it does not parse (an OS reports dates its own way). `now` is the
 * caller's clock: in a render that is `useNow`'s, or the `<Ago>` component
 * (components/ago.tsx), never a bare `Date.now()`.
 */
export function ago(iso: string | null | undefined, now: number): string {
  if (iso === null || iso === undefined) return DASH
  const t = Date.parse(iso)
  return Number.isNaN(t) ? iso : since((now - t) / 1000)
}

/** Whole days ago as a phrase, for a source whose resolution is a day. */
export function daysAgo(days: number | null | undefined): string {
  if (days === null || days === undefined || !Number.isFinite(days)) return DASH
  if (days <= 0) return 'today'
  if (days === 1) return 'yesterday'
  if (days < 30) return `${String(days)} days ago`
  const [n, unit] = days < 365 ? [Math.round(days / 30), 'month'] : [Math.round(days / 365), 'year']
  return `${String(n)} ${unit}${n === 1 ? '' : 's'} ago`
}

/** The same, forwards. */
export function inDays(days: number): string {
  if (days <= 0) return 'today'
  if (days === 1) return 'tomorrow'
  return `in ${String(days)} days`
}

/** A temperature in °C, whole degrees. */
export function temp(c: number | null | undefined): string {
  return c === null || c === undefined || !Number.isFinite(c) ? DASH : `${c.toFixed(0)}°`
}

/** A countdown, same one-unit rule as `since`. */
export function until(seconds: number | null | undefined): string {
  if (seconds === null || seconds === undefined || !Number.isFinite(seconds)) return DASH
  if (seconds <= 0) return 'now'
  return seconds < 90 ? `${String(Math.round(seconds))} s` : span(seconds)
}

/** SMBIOS spells it "12th Gen Intel(R) Core(TM) i5-12600K" or "… 7800X3D 8-Core Processor". Nobody says that. */
export function cpuName(v: string | null | undefined): string {
  return v === null || v === undefined
    ? DASH
    : v
        .replace(/\((R|TM)\)/g, '')
        .replace(/\s\d+-Core Processor\s*$/, '')
        .replace(/\s+/g, ' ')
        .trim()
}

/** "Micro-Star International Co., Ltd." is a legal name, not a brand. */
export function shortVendor(v: string | null | undefined): string {
  if (v === null || v === undefined) return DASH
  return v
    .replace(/Micro-Star International Co\., Ltd\.?/i, 'MSI')
    .replace(/American Megatrends International, LLC\.?/i, 'AMI')
    .replace(/Apple Inc\.?/i, 'Apple')
    .replace(/Gigabyte Technology Co\., Ltd\.?/i, 'Gigabyte')
    .replace(/, (Inc|LLC|Ltd)\.?$/i, '')
}

let byName: Map<string, string> | undefined
/** Every country's English name with its two letters, read once from what the browser knows. */
function codes(): Map<string, string> {
  if (byName !== undefined) return byName
  byName = new Map([['Hong Kong', 'HK']])
  const names = new Intl.DisplayNames(['en'], { type: 'region', fallback: 'none' })
  const A = 65
  for (let i = 0; i < 26 * 26; i++) {
    const code = String.fromCharCode(A + Math.floor(i / 26), A + (i % 26))
    const name = names.of(code)
    // A country no longer there (`DD`) carries the name of today's, which has letters of its own.
    if (name !== undefined && new Intl.Locale(`und-${code}`).region === code) byName.set(name, code)
  }
  return byName
}

/** A country's flag, from its name or its two letters. Null when it is not one we know. */
export function flagOf(country: string | undefined | null): string | null {
  if (country === undefined || country === null) return null
  const code = /^[A-Z]{2}$/.test(country) ? country : codes().get(country)
  if (code === undefined) return null
  return [...code].map((c) => String.fromCodePoint(0x1f1a5 + c.charCodeAt(0))).join('')
}

/** A country with its flag before it, for where a VPN comes out. */
export function flag(country: string | undefined | null): string {
  if (country === undefined || country === null || country === '') return DASH
  return `${flagOf(country) ?? '🌐'} ${country}`
}

/**
 * `YYYY-MM-DD` in the box's timezone, so a daily column is the day you lived
 * rather than the day UTC was having.
 */
export const localDay = (ms: number): string => new Date(ms).toLocaleDateString('en-CA')

/** A release as people say it: "0.5.0+48" is "0.5.0 (48)", and where a build came from is left out. */
export function release(v: string): string {
  const [main = v, build] = v.split('+')
  return build === undefined || !/^\d+$/.test(build) ? main : `${main} (${build})`
}
