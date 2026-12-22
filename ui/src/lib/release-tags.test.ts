import { describe, expect, it } from 'vitest'
import { CALENDAR_TAG } from './release-tags'

describe('the calendar tag', () => {
  it('reads Lemonade’s releases and drops its candidates and the old line', () => {
    expect(CALENDAR_TAG.exec('v2026.40.0')?.[1]).toBe('2026.40.0')
    expect(CALENDAR_TAG.exec('v2026.9.12')?.[1]).toBe('2026.9.12')
    expect(CALENDAR_TAG.test('candidate-v2026.41.0')).toBe(false)
    expect(CALENDAR_TAG.test('v10.8.1')).toBe(false)
    expect(CALENDAR_TAG.test('2026.40.0')).toBe(false)
  })
})
