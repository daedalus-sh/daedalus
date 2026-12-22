import { expect, it } from 'vitest'
import { conclusionTone, conclusionWord } from './parse'

it('says how a run ended, as a tone and a word', () => {
  expect(conclusionTone('completed', 'success')).toBe('ok')
  expect(conclusionTone('completed', 'failure')).toBe('bad')
  expect(conclusionTone('completed', 'cancelled')).toBe('warn')
  expect(conclusionTone('in_progress', null)).toBe('accent')
  expect(conclusionWord('in_progress', null)).toBe('running')
  expect(conclusionWord('completed', 'timed_out')).toBe('timed out')
})
