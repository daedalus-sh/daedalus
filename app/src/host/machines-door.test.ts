import { afterEach, describe, expect, it } from 'vitest'
import { machinesAtController, observedColumns, standingColumns, standingOf } from './machines-door'

describe('machines door', () => {
  afterEach(() => {
    delete process.env.DAEDALUS_MACHINES_OWNER
  })

  it('is the controller only at rust', () => {
    expect(machinesAtController()).toBe(false)
    process.env.DAEDALUS_MACHINES_OWNER = 'node'
    expect(machinesAtController()).toBe(false)
    process.env.DAEDALUS_MACHINES_OWNER = 'rust'
    expect(machinesAtController()).toBe(true)
  })

  it('sends a sighting by the row column names', () => {
    expect(
      observedColumns({
        agentVersion: '2',
        lanIp: '192.168.0.9',
        lastSeenAt: new Date('2026-12-18T09:30:00.123Z'),
      }),
    ).toEqual({
      agent_version: '2',
      lan_ip: '192.168.0.9',
      last_seen_at: '2026-12-18T09:30:00.123Z',
    })
  })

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
