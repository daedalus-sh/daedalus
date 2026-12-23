import { describe, expect, it } from 'vitest'
import type { BrokeTime } from '../host/controller/generated'
import { badly, howLong, monthOf } from './broke'

const NOW = new Date(2026, 11, 23, 9, 0).getTime()
const time = (from: number, to: number | null): BrokeTime => ({
  name: 'notes',
  owner: null,
  from: from / 1000,
  to: to === null ? null : to / 1000,
})

describe('the last thirty days', () => {
  it('ends today and puts each time on the day it began', () => {
    const at = new Date(2026, 11, 20, 23, 50).getTime()
    const month = monthOf([time(at, at + 1_800_000)], NOW)
    expect(month).toHaveLength(30)
    expect(month.at(-1)?.day).toBe('2026-12-23')
    expect(month.filter((d) => d.times.length > 0).map((d) => d.day)).toEqual(['2026-12-20'])
  })
  it('says how long, and that it goes on', () => {
    expect(howLong(time(NOW - 3_600_000, NOW - 3_000_000), NOW)).toBe('Did not answer for 10 min')
    expect(howLong(time(NOW - 600_000, null), NOW)).toBe('Does not answer, for 10 min')
    expect(badly(time(NOW - 600_000, null), NOW)).toBe(false)
  })
})
