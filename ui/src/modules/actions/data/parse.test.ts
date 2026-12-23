import { expect, it } from 'vitest'
import { dateOf, ending, endingWord, placesOf } from './parse'

it('says how a run ended', () => {
  expect(ending('completed', 'success')).toBe('ok')
  expect(ending('completed', 'timed_out')).toBe('bad')
  expect(ending('completed', 'cancelled')).toBe('off')
  expect(ending('in_progress', null)).toBe('run')
  expect(endingWord('queued', null)).toBe('Waiting')
  expect(endingWord('completed', 'failure')).toBe('Failed')
  expect(endingWord('completed', 'something_new')).toBe('Done')
})

it('puts a day in the year that is behind us', () => {
  const today = new Date(2027, 0, 5, 12)
  expect(dateOf('1/5', today)).toBe('2027-01-05')
  expect(dateOf('12/24', today)).toBe('2026-12-24')
})

it('tells where the jobs ran', () => {
  expect(placesOf(['ubuntu-latest', 'xcode-27'])).toEqual(['Linux', 'macOS'])
  expect(placesOf(['self-hosted macos', ''])).toEqual(['At home'])
  expect(placesOf(['self-hosted', 'macOS', 'ARM64', 'windows-latest'])).toEqual([
    'At home',
    'Windows',
  ])
})
