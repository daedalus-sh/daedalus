import { describe, expect, it } from 'vitest'
import { apply, diff, isEmpty } from './diff'

describe('league diff', () => {
  const a = {
    gameData: { gameTime: 61.2, mapName: 'Map11' },
    allPlayers: [
      { championName: 'Ahri', scores: { kills: 1, deaths: 0 }, items: [{ itemID: 1056 }] },
      { championName: 'Zed', scores: { kills: 0, deaths: 1 }, items: [] },
    ],
    events: { Events: [{ EventID: 0, EventName: 'GameStart' }] },
    gone: true,
  }
  const b = {
    gameData: { gameTime: 62.2, mapName: 'Map11' },
    allPlayers: [
      {
        championName: 'Ahri',
        scores: { kills: 2, deaths: 0 },
        items: [{ itemID: 1056 }, { itemID: 3020 }],
      },
      { championName: 'Zed', scores: { kills: 0, deaths: 2 }, items: [] },
    ],
    events: {
      Events: [
        { EventID: 0, EventName: 'GameStart' },
        { EventID: 1, EventName: 'ChampionKill' },
      ],
    },
    added: null,
  }

  it('rebuilds the second body from the first', () => {
    const d = diff(a, b)
    expect(apply(a, d)).toEqual(b)
    expect(a.gameData.gameTime).toBe(61.2)
  })

  it('round trips reserved JSON keys as ordinary data', () => {
    const target: unknown = JSON.parse('{"__proto__":{"n":1},"constructor":2}')
    const result = apply({}, diff({}, target))
    expect(result).toStrictEqual(target)
    expect(Object.getPrototypeOf(result as object)).toBe(Object.prototype)
    expect(apply([], { set: [[['length'], 900]], del: [] })).toEqual([])
    expect(apply({ a: [1] }, { set: [[['a', 1], 2]], del: [] })).toEqual({ a: [1] })
  })

  it('names only what moved', () => {
    const d = diff(a, b)
    expect(d.set.map(([p]) => p.join('.'))).toEqual([
      'gameData.gameTime',
      'allPlayers.0.scores.kills',
      'allPlayers.0.items',
      'allPlayers.1.scores.deaths',
      'events.Events',
      'added',
    ])
    expect(d.del).toEqual([['gone']])
    expect(isEmpty(diff(b, structuredClone(b)))).toBe(true)
  })

  it('replaces values of another shape whole', () => {
    expect(apply({ x: 1 }, diff({ x: 1 }, 'phase'))).toBe('phase')
    expect(apply(null, diff(null, { x: [1] }))).toEqual({ x: [1] })
    expect(apply({ x: [1] }, diff({ x: [1] }, null))).toBe(null)
  })
})
