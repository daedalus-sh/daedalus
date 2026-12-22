import { expect, it } from 'vitest'
import { groupZones } from './timezones'

it('groups by region with the region-less names first', () => {
  expect(groupZones(['America/Montevideo', 'Europe/Berlin', 'Europe/Oslo', 'UTC'])).toEqual([
    { region: 'Universal', zones: ['UTC'] },
    { region: 'America', zones: ['America/Montevideo'] },
    { region: 'Europe', zones: ['Europe/Berlin', 'Europe/Oslo'] },
  ])
})
