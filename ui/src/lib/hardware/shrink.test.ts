import { expect, it } from 'vitest'
import { fitted } from './shrink'

it('fits a picture whole and never makes it larger', () => {
  expect(fitted(4032, 3024)).toEqual({ w: 1200, h: 900 })
  expect(fitted(300, 200)).toEqual({ w: 300, h: 200 })
  expect(fitted(9000, 2)).toEqual({ w: 1200, h: 1 })
})
