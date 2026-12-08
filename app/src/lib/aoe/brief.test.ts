import { describe, expect, it } from 'vitest'
import { analyse, type Lobby, type Names, NO_NAMES, type Op } from './analysis'
import { brief, buildOrder, resultOf } from './brief'

const lobby: Lobby = {
  gameId: 'g',
  owner: 1,
  startedAt: 1_800_000_000,
  version: '68.9',
  build: 188329,
  players: [
    { player_number: 1, name: 'ana', civ_id: 2, color_id: 0, player_type: 2, resolved_team_id: 1 },
    { player_number: 2, name: 'bo', civ_id: 35, color_id: 1, player_type: 2, resolved_team_id: 1 },
  ],
  settings: { resolved_map_id: 13 },
  map: { width: 2, height: 2 },
}

const names: Names = {
  ...NO_NAMES,
  unit: (id) => ({ 83: 'Villager', 4: 'Archer', 38: 'Knight' })[id],
  building: (id) => ({ 101: 'Stable', 70: 'House' })[id],
  tech: (id) => ({ 102: 'Castle Age' })[id],
}

let i = 0
const op = (t: number, k: string, rest: Record<string, unknown> = {}): Op => ({
  i: i++,
  t,
  k,
  ...rest,
})
const state = (t: number, mine: number, theirs: number): Op =>
  op(t, 'state', {
    players: [
      { p: 1, resources: mine, objects: 40 },
      { p: 2, resources: 300, objects: theirs },
    ],
  })

const ops: Op[] = [
  op(500_000, 'chat', { text: '@#1<player_id,1,1> advanced to the Feudal Age.' }),
  op(510_000, 'chat', { text: '@#2<player_id,2,2> advanced to the Feudal Age.' }),
  state(560_000, 300, 50),
  op(600_000, 'chat', { text: '--Villager Created--' }),
  op(610_000, 'build', { p: 2, building: 101, x: 1, y: 1 }),
  op(620_000, 'queue', { p: 2, unit: 38, amount: 12 }),
  op(630_000, 'research', { p: 2, tech: 102 }),
  op(640_000, 'chat', {
    text: '<RED>--Warning: You are being attacked by Player 2 <player_id,2,2>!!!--',
  }),
  state(680_000, 1500, 60),
]

describe('brief', () => {
  const a = analyse(lobby, ops, names)
  const b = brief({
    lobby,
    analysis: a,
    ops,
    names,
    live: true,
    holding: false,
    since: null,
    window: 120,
  })

  it('says out loud what needs saying', () => {
    expect(b.alerts).toEqual([
      'Under attack by bo (warned 40 s ago).',
      'No villager created for 80 s: is the Town Center idle?',
      '1,500 resources banked in the Feudal Age: spend them.',
      'bo clicked Castle Age at 10:30: it lands about 13:10.',
      'bo placed a first Stable at 10:10.',
      'bo queued 12 military units in the last 3 minutes, you 0.',
    ])
  })

  it('takes team 1 as no team: everyone else is an enemy', () => {
    expect(b.allies).toEqual([])
    expect(b.enemies.map((e) => e.name)).toEqual(['bo'])
    expect(b.enemies[0]?.queuedLately).toEqual({ Knight: 12 })
    expect(b.enemies[0]?.objectsTwoMinutesAgo).toBe(50)
  })

  it('lists what happened since the cursor', () => {
    const later = brief({
      lobby,
      analysis: a,
      ops,
      names,
      live: true,
      holding: false,
      since: 605_000,
      window: 60,
    })
    expect(later.happened).toEqual([
      '10:30 bo clicks Castle Age',
      '10:40 bo attacks the recording player',
    ])
    expect(b.happened).toContain('10:00 Villager Created')
  })

  it('keeps the build order folded', () => {
    const p = a.players[1]
    if (p === undefined) throw new Error('no second player')
    expect(buildOrder(a, p)).toEqual(['10:10 Stable', '10:30 Castle Age'])
  })
})

describe('resultOf', () => {
  it('reads a resignation', () => {
    expect(
      resultOf([
        { me: true, resigned: false },
        { me: false, resigned: true },
      ]),
    ).toBe('win')
    expect(
      resultOf([
        { me: true, resigned: true },
        { me: false, resigned: false },
      ]),
    ).toBe('loss')
    expect(
      resultOf([
        { me: true, resigned: false },
        { me: false, resigned: false },
      ]),
    ).toBeNull()
  })
})
