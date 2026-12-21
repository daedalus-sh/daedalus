import { describe, expect, it } from 'vitest'
import { standingColumns, standingOf } from './machines-door'

describe('machines door', () => {
  it('carries a standing there and back', () => {
    const s = {
      state: 'revoked' as const,
      approvedAt: new Date('2026-12-01T00:00:00.000Z'),
      approvedBy: 'admin',
      revokedAt: null,
    }
    expect(standingColumns(s)).toEqual({
      state: 'revoked',
      approved_at: '2026-12-01T00:00:00.000Z',
      approved_by: 'admin',
      revoked_at: null,
    })
    // As the controller answers it: its own time format.
    expect(
      standingOf({
        state: 'revoked',
        approved_at: '2026-12-01T00:00:00.000000+00:00',
        approved_by: 'admin',
        revoked_at: null,
      }),
    ).toEqual(s)
    expect(standingOf(null)).toBeNull()
    expect(() => standingOf({ state: 'pending' })).toThrow()
  })
})
