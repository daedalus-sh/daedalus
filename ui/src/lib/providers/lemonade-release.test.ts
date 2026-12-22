import { describe, expect, it } from 'vitest'
import { CALENDAR_TAG } from '../release-tags'
import { checkPin, LEMONADE_RELEASES } from './lemonade-release'

const TAG = 'v2026.40.0'
const sha = (c: string) => c.repeat(64)
describe('a pin', () => {
  const good = {
    version: TAG,
    url: `${LEMONADE_RELEASES}${TAG}/lemonade.msi`,
    size: 10,
    sha256: sha('f'),
  }

  it('is kept as the agent would take it', () => {
    expect(checkPin(good, 'pin')).toEqual(good)
  })

  it('is refused when any part would be refused by the agent', () => {
    expect(() => checkPin({ ...good, version: '10.8.1' }, 'pin')).toThrow(/version/)
    expect(() =>
      checkPin({ ...good, url: `${LEMONADE_RELEASES}v2026.39.0/lemonade.msi` }, 'pin'),
    ).toThrow(/url/)
    expect(() => checkPin({ ...good, url: `${LEMONADE_RELEASES}${TAG}/../x.msi` }, 'pin')).toThrow(
      /url/,
    )
    expect(() => checkPin({ ...good, size: 0 }, 'pin')).toThrow(/size/)
    expect(() => checkPin({ ...good, size: 2 ** 31 + 1 }, 'pin')).toThrow(/size/)
    expect(() => checkPin({ ...good, sha256: 'abc' }, 'pin')).toThrow(/sha256/)
    expect(() => checkPin(null, 'pin')).toThrow(/object/)
  })
})

describe('the calendar tag', () => {
  it('reads Lemonade’s releases and drops its candidates and the old line', () => {
    expect(CALENDAR_TAG.exec('v2026.40.0')?.[1]).toBe('2026.40.0')
    expect(CALENDAR_TAG.exec('v2026.9.12')?.[1]).toBe('2026.9.12')
    expect(CALENDAR_TAG.test('candidate-v2026.41.0')).toBe(false)
    expect(CALENDAR_TAG.test('v10.8.1')).toBe(false)
    expect(CALENDAR_TAG.test('2026.40.0')).toBe(false)
  })
})
