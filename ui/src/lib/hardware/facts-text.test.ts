import { expect, it } from 'vitest'
import { factsError, factsText, readFacts } from './facts-text'

it('reads a fact a line, and the rest as the sentence', () => {
  expect(readFacts('A quiet disk.\n Size:  16 TB \n\nBus: SATA: 6 Gb')).toEqual({
    detail: 'A quiet disk.',
    specs: [
      { k: 'Size', v: '16 TB' },
      { k: 'Bus', v: 'SATA: 6 Gb' },
    ],
  })
  // Half a fact is a sentence, not a fact with nothing in it.
  expect(readFacts('Size:')).toEqual({ detail: 'Size:', specs: [] })
  expect(readFacts('')).toEqual({ detail: '', specs: [] })
})

it('writes what it reads', () => {
  const specs = [{ k: 'Size', v: '16 TB' }]
  expect(readFacts(factsText('A quiet disk.', specs))).toEqual({ detail: 'A quiet disk.', specs })
})

it('says what the server would not keep', () => {
  expect(factsError(readFacts('Size: 16 TB'))).toBeNull()
  expect(factsError(readFacts(`Size: ${'x'.repeat(121)}`))).toContain('Size')
  expect(factsError(readFacts('x'.repeat(301)))).not.toBeNull()
  expect(factsError(readFacts('a: b\n'.repeat(25)))).not.toBeNull()
})
