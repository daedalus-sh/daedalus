import { describe, expect, it } from 'vitest'
import { originOf } from './origin'

describe('where a request came from', () => {
  it('is the browser’s origin, not the container’s', () => {
    const request = new Request('http://app-daedalus:3000/', {
      headers: { 'x-forwarded-proto': 'https', 'x-forwarded-host': 'daedalus.example.test' },
    })
    expect(originOf(request)).toBe('https://daedalus.example.test')
  })

  it('takes the first of a forwarded list', () => {
    const list = new Request('http://app-daedalus:3000/', {
      headers: { 'x-forwarded-proto': 'https, http', 'x-forwarded-host': 'a.test, b.test' },
    })
    expect(originOf(list)).toBe('https://a.test')
  })

  it('falls back to the request itself', () => {
    expect(originOf(new Request('http://localhost:3000/x'))).toBe('http://localhost:3000')
  })
})
