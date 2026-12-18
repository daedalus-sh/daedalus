import { describe, expect, it } from 'vitest'
import { pageLogs } from './page-logs'

describe('a generic page’s logs', () => {
  it('lists every container, then every unit the module declares', () => {
    const logs = pageLogs({
      runs: ['zot'],
      units: ['registry-config-render', 'registry-prom-password'],
    })
    expect(logs.map((l) => l.source)).toEqual([
      { container: 'zot' },
      { unit: 'registry-config-render.service' },
      { unit: 'registry-prom-password.service' },
    ])
    expect(logs.map((l) => l.role)).toEqual(['container', 'unit', 'unit'])
  })

  it('keeps a template’s @ and still shows a module that runs no container', () => {
    expect(pageLogs({ runs: [], units: ['backup@'] })).toEqual([
      expect.objectContaining({ source: { unit: 'backup@.service' }, label: 'backup@' }),
    ])
  })

  it('shows nothing for a module that runs nothing', () => {
    expect(pageLogs({ runs: [], units: [] })).toEqual([])
  })
})
