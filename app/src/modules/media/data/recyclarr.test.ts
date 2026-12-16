import { expect, it } from 'vitest'
import { syncRows } from './recyclarr'

it('uses the message and newest counts per instance even when the latest value is zero', () => {
  const entries = [
    JSON.stringify({ timestamp: 'new', message: 'movies: Updated 0 Existing Custom Formats' }),
    JSON.stringify({ timestamp: 'old', message: 'movies: Updated 7 Existing Custom Formats' }),
    JSON.stringify({ timestamp: 'old', message: 'movies: Skipped 4 Custom Formats' }),
    'shows: Updated 2 Custom Formats',
    '{"malformed":"shows: Updated 8 Custom Formats',
    JSON.stringify({ other: 'private: Updated 3 Custom Formats' }),
  ].map((line) => ({ line }))
  expect(syncRows(entries)).toEqual([
    { instance: 'movies', updated: 0, skipped: 4 },
    { instance: 'shows', updated: 2, skipped: 0 },
  ])
})
