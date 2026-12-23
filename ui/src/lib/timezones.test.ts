import { expect, it } from 'vitest'
import { groupZones, zoneName } from './timezones'

it('groups by region with the region-less names first', () => {
  expect(groupZones(['America/Montevideo', 'Europe/Berlin', 'Europe/Oslo', 'UTC'])).toEqual([
    { region: 'Universal', zones: ['UTC'] },
    { region: 'America', zones: ['America/Montevideo'] },
    { region: 'Europe', zones: ['Europe/Berlin', 'Europe/Oslo'] },
  ])
})

it('names a zone by its city', () => {
  expect(zoneName('America/Argentina/Buenos_Aires')).toBe('Buenos Aires, Argentina')
  expect(zoneName('Europe/Berlin')).toBe('Berlin')
  expect(zoneName('UTC')).toBe('UTC')
})
