import { describe, expect, it } from 'vitest'
import { compareVersions, releaseVersion } from './release-version'

describe('the agent release the box applies (wave 6.3.8)', () => {
  it('compares versions by number, not by text', () => {
    const v = (s: string) => releaseVersion(s) ?? [0, 0, 0]
    expect(compareVersions(v('0.40.10'), v('0.40.9'))).toBeGreaterThan(0)
    expect(compareVersions(v('0.40.0'), v('0.40.0'))).toBe(0)
    expect(compareVersions(v('0.39.4'), v('0.40.0'))).toBeLessThan(0)
    expect(releaseVersion('1.2')).toBeNull()
  })
})
