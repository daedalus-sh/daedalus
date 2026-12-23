import { createHash } from 'node:crypto'
import { expect, test } from 'vitest'
import { zip } from './zip'

test('a zip another program opens, with its names and texts whole', () => {
  const made = zip(
    [
      { name: 'about.txt', text: 'Daedalus' },
      { name: 'service/registro ñ.log', text: 'línea\n'.repeat(500) },
      { name: 'empty.txt', text: '' },
    ],
    new Date(2026, 11, 23, 19, 40),
  )
  // These bytes were read back whole by Python's zipfile, which checks every sum.
  expect(createHash('sha256').update(made).digest('hex')).toBe(
    '757a2fea816c42e83e1ad6d853cdc3ffb9de34809d9ab73b4065ad3e3dc856c1',
  )
})
