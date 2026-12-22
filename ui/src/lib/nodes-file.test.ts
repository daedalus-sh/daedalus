import { describe, expect, it } from 'vitest'
import { NODE_NAME_RE, slugOf } from './nodes-file'

describe('a node’s name', () => {
  it('is the hostname as a DNS label', () => {
    expect(slugOf("Santiago's MacBook Pro (2)")).toBe('santiagos-macbook-pro-2')
    expect(slugOf('SANTI-PC')).toBe('santi-pc')
    expect(slugOf('--x--')).toBe('x')
    expect(slugOf('a'.repeat(40))).toHaveLength(32)
    expect(slugOf('')).toBe('')
  })
  it('accepts labels and refuses the rest', () => {
    for (const ok of ['gaming-pc', 'a', 'mac2', 'x'.repeat(32)])
      expect(NODE_NAME_RE.test(ok), ok).toBe(true)
    for (const bad of ['', '-pc', 'pc-', 'Gaming', 'a.b', 'x'.repeat(33)]) {
      expect(NODE_NAME_RE.test(bad), bad).toBe(false)
    }
  })
})
