import { beforeEach, describe, expect, it, vi } from 'vitest'

// Wave 6.3.5, continued: once the controller owns the machines, the game
// tables' reads ask its `machines.rows` (host/machines-rows.ts) and answer
// as their SQL did, so the Gaming tab's first paint keeps its shape after
// replication stops. The controller here answers from a list of images per
// table, applying `only`, `omit` and `sizeOnly` as
// agent/store/src/history/own.rs `game_rows` does.

const h = vi.hoisted(() => ({
  images: {} as Record<string, Record<string, unknown>[]>,
  asks: [] as Record<string, unknown>[],
}))

vi.mock('../../host/machines-door', () => ({ machinesAtController: () => true }))
vi.mock('../../host/db', () => ({ db: {} }))
vi.mock('../../core/ctx', () => ({
  makeCtx: async () => ({
    controller: {
      call: async (method: string, ask: Record<string, unknown>) => {
        expect(method).toBe('machines.rows')
        h.asks.push(ask)
        const all = h.images[ask.table as string] ?? []
        const size = { rows: all.length, bytes: JSON.stringify(all).length }
        if (ask.sizeOnly === true) return { rows: [], size }
        const only = ask.only as { column: string; value: unknown } | undefined
        const omit = (ask.omit as string[] | undefined) ?? []
        const rows = all
          .filter((r) => only === undefined || r[only.column] === only.value)
          .map((r) => {
            const out = { ...r }
            for (const c of omit) if (c in out) out[c] = out[c] === null ? null : true
            return out
          })
        return { rows, size }
      },
    },
  }),
}))

const league = await import('./league')
const aoe = await import('./aoe')

const game = (id: number, started: string | null, updated: string, cols = {}) => ({
  game_id: id,
  node_id: 'pc',
  started_at: started,
  ended_at: null,
  updated_at: updated,
  summary: { result: 'win', championId: 1 },
  champ_select: null,
  session: { phase: 'InProgress' },
  live: null,
  eog: null,
  detail: { big: true },
  timeline: null,
  frames: 3,
  ...cols,
})

const frame = (game_id: number, n: number, kind: string, key: string, bytes: number | null) => ({
  n,
  at: '2026-12-19T21:00:00+00:00',
  key,
  body: bytes === null ? null : { n },
  full: n === 0,
  kind,
  game_id,
  game_time: kind === 'live' ? n * 1.5 : null,
  ...(bytes === null ? {} : { body_bytes: bytes }),
})

beforeEach(() => {
  h.asks = []
  h.images = {
    league_latest: [
      {
        at: '2026-12-19T21:00:00.123456+00:00',
        key: '/x',
        seq: 4,
        body: { b: 1, a: 2 },
        kind: 'lcu',
        node_id: 'pc',
      },
    ],
    league_games: [
      game(1, '2026-12-18T10:00:00+00:00', '2026-12-18T11:00:00+00:00'),
      game(2, null, '2026-12-19T10:00:00+00:00', { detail: null, eog: { x: 1 } }),
      game(3, '2026-12-17T10:00:00+00:00', '2026-12-20T10:00:00+00:00'),
    ],
    league_frames: [
      frame(1, 2, 'live', '/liveclientdata/allgamedata', 40),
      frame(1, 0, 'live', '/liveclientdata/allgamedata', 100),
      frame(1, 1, 'lcu', '/lol-gameflow/v1/session', null),
      frame(2, 0, 'live', '/liveclientdata/allgamedata', 7),
      frame(1, 3, 'client', '', 25),
    ],
    aoe_clients: [{ at: '2026-12-19T21:00:00+00:00', body: { found: true }, node_id: 'pc' }],
    aoe_games: [
      {
        key: 'g1',
        ops: 2,
        lobby: { map: { terrain: 'AAAA' } },
        status: { live: false },
        node_id: 'pc',
        summary: { map: 'Arabia' },
        ended_at: '2026-12-18T11:00:00+00:00',
        started_at: '2026-12-18T10:00:00+00:00',
        updated_at: '2026-12-18T11:00:00+00:00',
      },
      {
        key: 'g2',
        ops: 0,
        lobby: null,
        status: null,
        node_id: 'pc',
        summary: {},
        ended_at: null,
        started_at: null,
        updated_at: '2026-12-19T11:00:00+00:00',
      },
    ],
    aoe_ops: [
      { key: 'g1', ops: [{ i: 2 }, { i: 3 }], count: 2, first: 2 },
      { key: 'g1', ops: [{ i: 0 }, { i: 1 }], count: 2, first: 0 },
      { key: 'g2', ops: [{ i: 0 }], count: 1, first: 0 },
    ],
    aoe_names: [{ id: 906, at: '2026-12-19T21:00:00+00:00', kind: 'tech', name: 'Thing' }],
  }
})

describe('the League tables from the controller', () => {
  it('reads the latest frames as rows', async () => {
    const [row] = await league.readLatest()
    expect(row).toEqual({
      nodeId: 'pc',
      kind: 'lcu',
      key: '/x',
      seq: 4,
      at: new Date('2026-12-19T21:00:00.123Z'),
      body: { b: 1, a: 2 },
    })
    // A body keeps its members in the order the controller sent them.
    expect(Object.keys(row?.body as object)).toEqual(['b', 'a'])
  })

  it('lists the newest games first, without their large columns', async () => {
    const list = await league.listGames(2)
    expect(h.asks[0]).toEqual({
      table: 'league_games',
      omit: ['champ_select', 'session', 'live', 'eog', 'detail', 'timeline'],
    })
    expect(list).toEqual([
      {
        gameId: 2,
        nodeId: 'pc',
        startedAt: null,
        endedAt: null,
        summary: { result: 'win', championId: 1 },
        frames: 3,
        hasDetail: false,
        hasTimeline: false,
        hasEog: true,
      },
      {
        gameId: 1,
        nodeId: 'pc',
        startedAt: new Date('2026-12-18T10:00:00Z'),
        endedAt: null,
        summary: { result: 'win', championId: 1 },
        frames: 3,
        hasDetail: true,
        hasTimeline: false,
        hasEog: false,
      },
    ])
  })

  it('reads one game by its id, whole', async () => {
    const g = await league.getGame(1)
    expect(h.asks[0]).toEqual({ table: 'league_games', only: { column: 'game_id', value: 1 } })
    expect(g?.detail).toEqual({ big: true })
    expect(g?.session).toEqual({ phase: 'InProgress' })
    expect(g?.updatedAt).toEqual(new Date('2026-12-18T11:00:00Z'))
    expect(await league.getGame(9)).toBeUndefined()
  })

  it('reads a game key frames in order', async () => {
    const frames = await league.framesOf(1, 'live', '/liveclientdata/allgamedata')
    expect(frames.map((f) => f.n)).toEqual([0, 2])
    expect(frames[1]).toEqual({
      gameId: 1,
      n: 2,
      at: new Date('2026-12-19T21:00:00Z'),
      kind: 'live',
      key: '/liveclientdata/allgamedata',
      gameTime: 3,
      full: false,
      body: { n: 2 },
    })
    expect((await league.framesOf(1)).map((f) => f.n)).toEqual([0, 1, 2, 3])
  })

  it('counts each key frames and their stored bytes, by kind and key', async () => {
    expect(await league.frameKeys(1)).toEqual([
      { kind: 'client', key: '', count: 1, bytes: 25 },
      { kind: 'lcu', key: '/lol-gameflow/v1/session', count: 1, bytes: null },
      { kind: 'live', key: '/liveclientdata/allgamedata', count: 2, bytes: 140 },
    ])
    expect(h.asks[0]).toEqual({
      table: 'league_frames',
      only: { column: 'game_id', value: 1 },
      omit: ['body'],
    })
  })

  it('sizes the three tables as the controller counts them', async () => {
    const s = await league.sizes()
    expect(s.map((t) => t.table)).toEqual(['league_latest', 'league_games', 'league_frames'])
    expect(s[1]).toEqual({
      table: 'league_games',
      bytes: JSON.stringify(h.images.league_games).length,
      rows: 3,
    })
    expect(h.asks.every((a) => a.sizeOnly === true)).toBe(true)
  })
})

describe('the Age of Empires tables from the controller', () => {
  it('reads the readers, a game, its operations in order and the names taught', async () => {
    expect(await aoe.readClients()).toEqual([
      { nodeId: 'pc', at: new Date('2026-12-19T21:00:00Z'), body: { found: true } },
    ])
    const g = await aoe.getGame('g1')
    expect(g?.lobby).toEqual({ map: { terrain: 'AAAA' } })
    expect(g?.startedAt).toEqual(new Date('2026-12-18T10:00:00Z'))
    expect(await aoe.opsOf('g1')).toEqual([{ i: 0 }, { i: 1 }, { i: 2 }, { i: 3 }])
    expect(await aoe.taughtNames()).toEqual([
      { kind: 'tech', id: 906, name: 'Thing', at: new Date('2026-12-19T21:00:00Z') },
    ])
  })

  it('lists the newest games first, without their lobbies', async () => {
    const list = await aoe.listGames(10)
    expect(list.map((g) => g.key)).toEqual(['g2', 'g1'])
    expect(list[1]).toEqual({
      key: 'g1',
      nodeId: 'pc',
      startedAt: new Date('2026-12-18T10:00:00Z'),
      endedAt: new Date('2026-12-18T11:00:00Z'),
      updatedAt: new Date('2026-12-18T11:00:00Z'),
      status: { live: false },
      summary: { map: 'Arabia' },
      ops: 2,
    })
    expect(h.asks[0]).toEqual({ table: 'aoe_games', omit: ['lobby'] })
    expect((await aoe.sizes()).map((t) => t.table)).toEqual(['aoe_clients', 'aoe_games', 'aoe_ops'])
  })
})
