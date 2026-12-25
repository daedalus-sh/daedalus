import { expect, it } from 'vitest'
import { sizeOf } from './words'

it('says a size the way a shop does', () => {
  expect([61, 699, 1024, 1536].map(sizeOf)).toEqual(['61 MB', '699 MB', '1 GB', '1.5 GB'])
})
