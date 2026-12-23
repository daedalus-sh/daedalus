import { describe, expect, it } from 'vitest'
import { changeLines, fieldLabel } from './apply-words'

describe('the apply bar', () => {
  it('names a field in words, known or not', () => {
    expect(fieldLabel('limitCpus')).toBe('CPU limit')
    expect(fieldLabel('network.dhcp.leaseTime')).toBe('DHCP lease time')
    expect(fieldLabel('description')).toBe('Description')
  })

  it('says whose setting it is, with old and new where the plan gives them', () => {
    expect(
      changeLines([
        {
          name: 'demo',
          fields: ['stage', 'env'],
          moves: [{ field: 'stage', from: 'lab', to: 'live' }],
        },
        { name: 'site', fields: ['identity.timezone'], moves: [] },
      ]),
    ).toEqual([
      { of: 'demo', field: 'Exposure', from: 'lab', to: 'live' },
      { of: 'demo', field: 'Variables', from: undefined, to: undefined },
      { of: 'Settings', field: 'Time zone', from: undefined, to: undefined },
    ])
  })
})
