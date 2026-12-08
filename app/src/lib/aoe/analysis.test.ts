import { describe, expect, it } from 'vitest'
import { analyse, clockText, type Lobby, type Op, summarise } from './analysis'
import { parseNames } from './names'

const lobby: Lobby = {
  gameId: 'g',
  owner: 1,
  startedAt: 1_800_000_000,
  version: '68.9',
  build: 188329,
  players: [
    { player_number: 1, name: 'ana', civ_id: 2, color_id: 0, player_type: 2 },
    { player_number: 2, name: 'bo', civ_id: 35, color_id: 1, player_type: 2 },
  ],
  settings: { resolved_map_id: 13, ranked: false, speed: 1.5 },
  map: { width: 2, height: 2 },
}

const names = parseNames(
  {
    objects: { 83: 'Villager', 4: 'Archer', 70: 'House' },
    technologies: { 101: 'Feudal Age', 22: 'Loom' },
    civilizations: { 2: { name: 'Franks' }, 35: { name: 'Lithuanians' } },
    maps: { 13: 'Coastal' },
    terrain: { 0: { name: 'Grass', colors: { level: '#339727' } } },
  },
  { data: { Unit: { 83: { Cost: { Food: 50 }, TrainTime: 25 } }, Building: {}, Tech: {} } },
)

let i = 0
const op = (t: number, k: string, rest: Record<string, unknown> = {}): Op => ({
  i: i++,
  t,
  k,
  ...rest,
})

const ops: Op[] = [
  op(1000, 'queue', { p: 1, unit: 83, amount: 2 }),
  op(2000, 'build', { p: 1, building: 70, x: 10, y: 12 }),
  op(2500, 'build', { p: 1, building: 70, x: 10, y: 12 }),
  op(3000, 'queue', { p: 2, unit: 4, amount: 5 }),
  op(4000, 'chat', { text: '--Villager Created--' }),
  op(4500, 'chat', { text: '--House Built--' }),
  op(5000, 'research', { p: 1, tech: 101 }),
  op(6000, 'state', {
    players: [
      { p: 1, resources: 700, objects: 15 },
      { p: 2, resources: 900, objects: 11 },
    ],
  }),
  op(60_000, 'chat', { text: '@#1<player_id,1,1> advanced to the Feudal Age.' }),
  op(61_000, 'chat', {
    text: '<RED>--Warning: You are being attacked by Player 2 <player_id,2,2>!!!--',
  }),
  op(62_000, 'chat', {
    text: '<RED>--Warning: You are being attacked by Player 2 <player_id,2,2>!!!--',
  }),
  op(63_000, 'chat', { text: 'gg' }),
  op(120_000, 'resign', { p: 2 }),
]

describe('analyse', () => {
  const a = analyse(lobby, ops, names)
  const [ana, bo] = a.players

  it('counts what was queued, by clicks, and names it', () => {
    expect(ana?.queued).toEqual([{ id: 83, name: 'Villager', count: 2, first: 1000, last: 1000 }])
    expect(ana?.villagersQueued).toBe(2)
    expect(bo?.militaryQueued).toBe(5)
    expect(ana?.civ).toBe('Franks')
  })

  it('takes a spot clicked twice as one building', () => {
    expect(ana?.placed.map((p) => p.count)).toEqual([1])
    expect(a.sites).toEqual([{ p: 1, id: 70, name: 'House', x: 10, y: 12, t: 2000 }])
  })

  it('tells an age clicked from an age reached', () => {
    expect(ana?.ages.feudal).toEqual({ clicked: 5000, reached: 60_000 })
    expect(bo?.ages.feudal).toBeUndefined()
  })

  it("keeps the game's notices to the recording player as outcomes", () => {
    expect(a.own.villagersCreated).toBe(1)
    expect(a.own.built).toEqual([{ text: 'House Built', count: 1 }])
    expect(a.own.attacks).toEqual([{ t: 61_000, by: 2 }])
    expect(a.chat).toEqual([{ t: 63_000, text: 'gg' }])
  })

  it("reads the game's own figures", () => {
    expect(bo?.state).toEqual({ t: 6000, resources: 900, objects: 11 })
    expect(bo?.resignedAt).toBe(120_000)
    expect(a.clock).toBe(120_000)
  })

  it('summarises the game for the list', () => {
    const s = summarise(lobby, a, names)
    expect(s.map).toBe('Coastal')
    expect(s.players[0]?.ages.feudal).toBe(60_000)
    expect(s.players[1]?.resigned).toBe(true)
    expect(clockText(s.duration)).toBe('2:00')
  })

  it('does without names', () => {
    const bare = analyse(lobby, ops)
    expect(bare.players[0]?.civ).toBe('civ 2')
    expect(bare.players[0]?.queued[0]?.name).toBe('unit 83')
  })

  it('lists the ids nothing names, once each, and a name laid over them takes', () => {
    const more = [
      ...ops,
      op(70_000, 'research', { p: 1, tech: 906 }),
      op(71_000, 'research', { p: 2, tech: 906 }),
    ]
    const before = analyse(lobby, more, names)
    expect(before.unnamed).toEqual([{ kind: 'tech', id: 906, label: 'tech 906' }])
    expect(before.players[0]?.researched.at(-1)?.name).toBe('tech 906')
    const taught = { ...names, tech: (id: number) => (id === 906 ? 'Fervor' : names.tech(id)) }
    const after = analyse(lobby, more, taught)
    expect(after.unnamed).toEqual([])
    expect(after.players[0]?.researched.at(-1)?.name).toBe('Fervor')
    expect(summarise(lobby, after, taught).mapId).toBe(13)
  })
})
