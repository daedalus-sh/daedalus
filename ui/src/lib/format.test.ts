import { describe, expect, it } from 'vitest'
import {
  ago,
  bytes,
  compact,
  DASH,
  daysAgo,
  duration,
  flag,
  hoursAgo,
  ms,
  num,
  pct,
  rate,
  since,
  temp,
  text,
  until,
} from './format'

// The one property every formatter must hold: null/undefined/NaN renders the
// em dash — "could not read this" must never look like a zero.
describe('null in, dash out', () => {
  it('holds for every formatter', () => {
    for (const f of [num, compact, bytes, rate, pct, since, ms, duration, until, daysAgo, temp]) {
      expect(f(null)).toBe(DASH)
      expect(f(undefined)).toBe(DASH)
    }
    expect(num(Number.NaN)).toBe(DASH)
    expect(bytes(Number.POSITIVE_INFINITY)).toBe(DASH)
    expect(text(null)).toBe(DASH)
    expect(text('')).toBe(DASH)
    expect(flag(null)).toBe(DASH)
    expect(flag('')).toBe(DASH)
    expect(ago(null, 0)).toBe(DASH)
  })
})

describe('ago', () => {
  it('places an ISO moment against the clock it is given', () => {
    const now = Date.parse('2026-01-02T00:00:00Z')
    expect(ago('2026-01-01T21:00:00Z', now)).toBe('3 h ago')
    expect(ago('2026-01-01T23:59:50Z', now)).toBe('just now')
  })
  it('keeps a string it cannot parse as the OS gave it', () => {
    expect(ago('yesterday-ish', 0)).toBe('yesterday-ish')
  })
})

describe('daysAgo', () => {
  it('says days, then months, then years', () => {
    expect(daysAgo(0)).toBe('today')
    expect(daysAgo(1)).toBe('yesterday')
    expect(daysAgo(12)).toBe('12 days ago')
    expect(daysAgo(90)).toBe('3 months ago')
    expect(daysAgo(800)).toBe('2 years ago')
  })
})

describe('num', () => {
  it('groups thousands and rounds to the asked digits', () => {
    expect(num(976228)).toBe('976,228')
    expect(num(1234.56, 1)).toBe('1,234.6')
    expect(num(0)).toBe('0')
  })
})

describe('compact', () => {
  it('shortens by magnitude', () => {
    expect(compact(999)).toBe('999')
    expect(compact(1000)).toBe('1k')
    expect(compact(976228)).toBe('976k')
    expect(compact(1_500_000)).toBe('1.5M')
    expect(compact(15_000_000)).toBe('15M')
    expect(compact(1_200_000_000)).toBe('1.2B')
    expect(compact(20_000_000_000)).toBe('20B')
  })
})

describe('bytes', () => {
  it('picks the unit and the precision', () => {
    expect(bytes(0)).toBe('0 B')
    expect(bytes(1023)).toBe('1023 B')
    expect(bytes(1024)).toBe('1.0 KB')
    expect(bytes(10 * 1024)).toBe('10 KB')
    expect(bytes(1024 ** 3 * 1.5)).toBe('1.5 GB')
    expect(bytes(1024 ** 5)).toBe('1.0 PB')
  })

  it('clamps at PB rather than inventing a unit', () => {
    expect(bytes(1024 ** 6)).toBe('1024 PB')
  })
})

describe('rate', () => {
  it('is bytes with a denominator', () => {
    expect(rate(1024)).toBe('1.0 KB/s')
  })
})

describe('pct', () => {
  it('formats with the asked digits', () => {
    expect(pct(12.34, 1)).toBe('12.3%')
    expect(pct(0)).toBe('0%')
  })
})

describe('since', () => {
  it('one unit, and "just now" under the minute', () => {
    expect(since(30)).toBe('just now')
    expect(since(45)).toBe('1 min ago')
    expect(since(5399)).toBe('90 min ago')
    expect(since(2 * 3600)).toBe('2 h ago')
    expect(since(3 * 86400)).toBe('3 days ago')
    expect(since(2 * 31536000)).toBe('2 years ago')
  })
})

describe('hoursAgo', () => {
  it('says minutes under two hours, and never a fraction', () => {
    expect(hoursAgo(0.16527777777777777)).toBe('10 min ago')
    expect(hoursAgo(0)).toBe('1 min ago')
    expect(hoursAgo(1.5)).toBe('90 min ago')
    expect(hoursAgo(5.99)).toBe('6 hours ago')
  })
})

describe('ms', () => {
  it('spans the five orders of magnitude readably', () => {
    expect(ms(999)).toBe('999 ms')
    expect(ms(1000)).toBe('1.0 s')
    expect(ms(59_400)).toBe('59.4 s')
    expect(ms(145_000)).toBe('2 min 25 s')
  })
})

describe('duration and until', () => {
  it('measures a span rather than a distance from now', () => {
    expect(duration(59)).toBe('59 s')
    expect(duration(60)).toBe('1 min')
    expect(duration(2 * 3600)).toBe('2 h')
  })

  it('counts down and bottoms out at now', () => {
    expect(until(0)).toBe('now')
    expect(until(-5)).toBe('now')
    expect(until(89)).toBe('89 s')
    expect(until(120)).toBe('2 min')
  })
})

describe('flag', () => {
  it('knows the fleet countries and degrades to the globe', () => {
    expect(flag('Germany')).toBe('🇩🇪 Germany')
    expect(flag('Utopia')).toBe('🌐 Utopia')
  })
})
