import { readFileSync } from 'node:fs'
import { describe, expect, it } from 'vitest'
import { brief } from './brief'
import { finished, form, kda } from './form'
import { damageKind, findItem, mix, openPaths, parseCatalogue, quote, remaining } from './items'
import { objectives, RULES, structure } from './objectives'
import { type GameSummary, type LiveEvent, liveSummary } from './summary'

// The sums the League MCP tools answer with (the controller's since 6.9.5).

const sample: unknown = JSON.parse(
  readFileSync(new URL('./riot-live-sample.json', import.meta.url), 'utf8'),
)

const ev = (
  id: number,
  name: string,
  time: number,
  detail: LiveEvent['detail'] = {},
): LiveEvent => ({
  id,
  name,
  time,
  detail,
})
const sideOf = (n: string) => (n === 'Blue' ? 'ORDER' : n === 'Red' ? 'CHAOS' : null)

describe('objectives', () => {
  it('reads a structure from its name', () => {
    expect(structure('Turret_T1_L_03_A')).toBeNull()
    expect(structure('Turret_TOrder_L0_P3_1234')).toEqual({
      side: 'ORDER',
      lane: 'bot',
      which: 'outer',
    })
    expect(structure('Inhib_TChaos_L2_P1')?.lane).toBe('top')
  })

  it('times the first dragon and the next one', () => {
    const before = objectives([], 4 * 60, sideOf)
    const dragon = before.timers.find((t) => t.what === 'Dragon')
    expect(dragon?.state).toBe('in')
    expect(dragon?.in).toBe(60)

    const after = objectives(
      [ev(1, 'DragonKill', 400, { KillerName: 'Red', DragonType: 'Fire' })],
      460,
      sideOf,
    )
    expect(after.sides.CHAOS.dragons).toEqual(['Fire'])
    expect(after.timers.find((t) => t.what === 'Dragon')?.at).toBe(400 + RULES.dragon.respawn)
  })

  it('counts a lost tower against its owner and a baron buff for its taker', () => {
    const o = objectives(
      [
        ev(1, 'TurretKilled', 700, { TurretKilled: 'Turret_TChaos_L1_P3_1', KillerName: 'Blue' }),
        ev(2, 'BaronKill', 1300, { KillerName: 'Blue' }),
      ],
      1330,
      sideOf,
    )
    expect(o.sides.ORDER.towers).toBe(1)
    expect(o.sides.CHAOS.towersLost).toHaveLength(1)
    expect(o.buffs).toEqual([{ side: 'ORDER', what: 'Baron', left: RULES.baron.buff - 30 }])
  })
})

const cat = parseCatalogue({
  data: {
    1: {
      name: 'Part A',
      gold: { total: 400, purchasable: true },
      maps: { 11: true },
      into: ['3'],
      tags: ['Damage'],
    },
    2: {
      name: 'Part B',
      gold: { total: 900, purchasable: true },
      maps: { 11: true },
      into: ['3'],
      tags: ['Damage'],
    },
    3: {
      name: 'Whole <b>Blade</b>',
      gold: { total: 3000, purchasable: true },
      maps: { 11: true },
      from: ['1', '2'],
      tags: ['Damage'],
    },
    4: {
      name: 'Robe',
      gold: { total: 1000, purchasable: true },
      maps: { 11: true },
      tags: ['SpellDamage'],
    },
    5: { name: 'Elsewhere', gold: { total: 1, purchasable: true }, maps: { 12: true } },
  },
})

describe('items', () => {
  it('keeps the purchasable items of the Rift, names without markup', () => {
    expect(cat.size).toBe(4)
    expect(cat.get(3)?.name).toBe('Whole Blade')
  })

  it('spends each held part once', () => {
    expect(remaining(cat, 3, [])).toBe(3000)
    expect(remaining(cat, 3, [1])).toBe(2600)
    expect(remaining(cat, 3, [1, 2])).toBe(1700)
  })

  it('lists what the bag builds into, and quotes an asked item', () => {
    const paths = openPaths(cat, [1], 2600)
    expect(paths).toEqual([
      { item: 'Whole Blade', id: 3, total: 3000, left: 2600, affordable: true },
    ])
    const it3 = findItem([cat], 'whole bla')
    expect(it3?.id).toBe(3)
    expect(it3 && quote(cat, it3, [1], 100)).toMatchObject({ left: 2600, affordable: false })
    expect(findItem([cat], 'nothing like it')).toBeNull()
  })

  it('names a build by where its gold went', () => {
    expect(damageKind(mix(cat, [{ id: 1, count: 2 }]))).toBe('physical')
    expect(damageKind(mix(cat, [{ id: 4, count: 1 }]))).toBe('magic')
    expect(damageKind(mix(cat, []))).toBeNull()
  })
})

describe('the live brief', () => {
  const live = liveSummary(sample)
  if (live === null) throw new Error('the sample is a game')
  const input = { live, raw: sample, kinds: {}, cat: null, changes: [], since: null }

  it('tells the game without the frame', () => {
    const b = brief(input)
    expect(b.cursor).toBe(live.gameTime)
    expect(b.you?.champion).toBe(live.teams.ORDER?.players[0]?.champion)
    // The sample is a game alone: nobody to outnumber.
    expect(b.alerts).toEqual([])
    expect(b.objectives.timers.map((t) => t.what)).toContain('Baron')
    // A reader pays for every byte: the brief is a fraction of the frame.
    expect(JSON.stringify(b).length).toBeLessThan(JSON.stringify(sample).length / 2)
  })

  it('holds only what is new for a reader with a cursor', () => {
    const changes = [
      { t: live.gameTime - 100, text: 'old' },
      { t: live.gameTime - 1, text: 'new' },
    ]
    const b = brief({ ...input, changes, since: live.gameTime - 10 })
    const lines = b.happened.events.join('\n')
    expect(lines).toContain('new')
    expect(lines).not.toContain('old')
  })
})

describe('form', () => {
  const g = (over: Partial<GameSummary>) => ({ summary: over as GameSummary })
  it('counts finished games only, and averages them', () => {
    const games = finished([
      g({
        result: 'win',
        champion: 'Ahri',
        championId: 103,
        kills: 4,
        deaths: 2,
        assists: 6,
        cs: 200,
        durationSecs: 1200,
      }),
      g({
        result: 'loss',
        champion: 'Ahri',
        championId: 103,
        kills: 1,
        deaths: 3,
        assists: 2,
        cs: 100,
        durationSecs: 600,
      }),
      g({ result: null, champion: 'Zed', championId: 238 }),
    ])
    const f = form(games)
    expect(f.games).toBe(2)
    expect(f.wins).toBe(1)
    expect(f.csPerMin).toBe(10)
    expect(f.champions[0]).toMatchObject({ name: 'Ahri', games: 2, wins: 1 })
    expect(kda(f.k, f.d, f.a)).toBe('2.60')
    expect(kda(3, 0, 1)).toBe('Perfect')
  })
})
