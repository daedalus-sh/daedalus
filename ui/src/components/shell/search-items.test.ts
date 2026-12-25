import { describe, expect, it } from 'vitest'
import { APP_ITEMS } from '../../lib/app-items'
import { MODULES } from '../../lib/modules/registry'
import { allPages } from '../../lib/places'
import { find, searchItems } from './search-items'

const items = searchItems(
  MODULES,
  {
    apps: ['demo', 'dns-tool'],
    nodes: [],
    logs: [
      { container: 'demo-worker' },
      { unit: 'nightly.service' },
      { unit: 'gluetun-argus-uplink.service' },
    ],
  },
  '/out',
)
const names = (q: string) => find(items, q).map((i) => [i.label, i.sub].filter(Boolean).join(' › '))

describe('Search', () => {
  it('holds every page, app, log and action, each once', () => {
    const ids = items.map((i) => i.id)
    expect(new Set(ids).size).toBe(ids.length)
    for (const p of allPages(MODULES)) expect(ids).toContain(p.key)
    expect(ids.filter((i) => i.startsWith('app:demo/'))).toHaveLength(APP_ITEMS.length)
    expect(ids).toContain('log:{"unit":"nightly.service"}')
    expect(ids).toContain('do:out')
  })

  it('drops no match, however weak: only what shares nothing is left out', () => {
    for (const item of items) {
      const word = (item.sub ?? item.label).split(' ')[0] ?? ''
      expect(find(items, word), word).toContain(item)
    }
    expect(find(items, 'zzqy')).toEqual([])
  })

  it('puts the thing itself before what is inside it and its logs', () => {
    expect(names('demo').slice(0, 2)).toEqual(['demo', 'demo › What changed'])
    expect(names('demo').at(-1)).toBe('demo-worker')
    expect(names('server')[0]).toBe('Home computer')
    expect(names('demo logs')[0]).toBe('demo › Logs')
  })

  it('takes the starts of words as an abbreviation, not any letters in order', () => {
    expect(names('dewo')).toContain('demo-worker')
    expect(names('gau')).toContain('gluetun-argus-uplink.service')
    expect(names('league')).not.toContain('gluetun-argus-uplink.service')
  })

  it('answers to everyday words', () => {
    expect(names('ads')).toContain('Network › Names')
    expect(names('dark')[0]).toBe('Use the dark theme')
    expect(names('temperature')).toContain('Home computer')
  })
})
