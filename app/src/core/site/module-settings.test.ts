import { describe, expect, it } from 'vitest'
import { inForce, moduleLists } from './module-settings'

const alice = { name: 'alice', uuid: 'a', op: true }

describe('module settings in modules.json', () => {
  it('reads each module’s roster and hidden list, skipping what does not decode', () => {
    const file = {
      managedBy: 'daedalus',
      version: 1,
      modules: {
        minecraft: {
          enabled: true,
          parts: {},
          settings: { players: [{ name: 'alice', uuid: 'a', op: true, extra: 1 }] },
        },
        t3code: { enabled: true, parts: {}, settings: { hiddenProjects: ['/p/a'] } },
        empty: { enabled: true, parts: {}, settings: { players: [], hiddenProjects: [] } },
        broken: { enabled: true, parts: {}, settings: { players: [{ name: 1 }] } },
        bare: { enabled: true, parts: {}, settings: { players: [{ name: 'b', uuid: 'b' }] } },
        none: { enabled: false },
      },
    }
    expect(moduleLists(file)).toEqual({
      players: {
        minecraft: [alice],
        empty: [],
        bare: [{ name: 'b', uuid: 'b', op: false }],
      },
      hiddenProjects: { t3code: ['/p/a'], empty: [] },
    })
    for (const nothing of [null, 'x', [], { modules: [] }]) {
      expect(moduleLists(nothing)).toEqual({ players: {}, hiddenProjects: {} })
    }
  })

  it('site.json wins for every id it names, an empty list too', () => {
    expect(inForce({ b: [], c: ['x'] }, { a: ['s'], b: ['s'] })).toEqual({
      a: ['s'],
      b: [],
      c: ['x'],
    })
  })
})
