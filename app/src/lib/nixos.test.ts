import { describe, expect, it } from 'vitest'
import { builtOn } from './nixos'

describe('version strings', () => {
  it('finds the date of the locked commit', () => {
    expect(builtOn('25.11.20260630.b6018f8')).toBe('2026-06-30')
    expect(builtOn('25.11pre-git')).toBeNull()
  })
})
