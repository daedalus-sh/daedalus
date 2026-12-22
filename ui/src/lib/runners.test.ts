import { describe, expect, it } from 'vitest'
import { parallelOf } from './runners'

describe('labels', () => {
  it('holds the parallel count to the agent’s bounds', () => {
    expect([undefined, 0, 2, 9, 1.5].map(parallelOf)).toEqual([1, 1, 2, 4, 1])
  })
})
