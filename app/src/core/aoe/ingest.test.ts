import { expect, it } from 'vitest'
import { validBatch } from './ingest'

it('checks the complete batch before replacing any saved operations', () => {
  const ops = (indices: number[]) => indices.map((i) => ({ i, k: 'event', t: 0 }))
  expect(validBatch(0, ops([0, 1]))).toBe(true)
  expect(validBatch(6, ops([6, 7]))).toBe(true)
  for (const indices of [[], [1], [0, 2], [0, 0]]) expect(validBatch(0, ops(indices))).toBe(false)
  expect(validBatch(-1, ops([-1]))).toBe(false)
  expect(validBatch(2 ** 31, ops([2 ** 31]))).toBe(false)
})
