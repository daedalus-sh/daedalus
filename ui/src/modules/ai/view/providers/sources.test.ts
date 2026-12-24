import { describe, expect, it } from 'vitest'
import type { Source } from '../../../../lib/providers/sources'
import type { GatewayData } from '../../data/gateway'
import { answerers } from './jobs'
import { choices, chosenNow, costOf, found, lostBy, modelsOf, nameFrom, stateOf } from './sources'

const source = (own: Partial<Source> = {}): Source => ({
  id: 'vercel_ai_gateway',
  kind: 'vercel',
  name: 'Vercel AI Gateway',
  base: null,
  on: true,
  every: true,
  chosen: [],
  leaving: false,
  keyedAt: null,
  problem: null,
  followedAt: 1,
  users: [],
  ...own,
})
type Route = GatewayData['routing']['routes'][number]
const route = (own: Partial<Route>): Route => ({
  id: 'x',
  alias: 'vercel_ai_gateway/*',
  upstream: 'vercel_ai_gateway/*',
  host: null,
  inDb: true,
  mode: null,
  daedalus: null,
  ...own,
})
const names = (of: ReturnType<typeof answerers>) => of.map((a) => [a.name, a.jobs[0]?.model])

describe('what is outside, in the picture', () => {
  const mine = route({ daedalus: { node: 'outside', kind: 'vercel_ai_gateway', id: '*' } })

  it('is each source once, also when it is off and has no row', () => {
    const off = source({ id: 'openai', kind: 'openai', name: 'Ours', on: false })
    const who = answerers([], [mine], [source(), off])
    expect(names(who)).toEqual([
      ['Vercel AI Gateway', 'All of its models'],
      ['Ours', 'All of its models'],
    ])
    expect(who.map((a) => a.awake)).toEqual([true, false])
  })
  it('is one source, not two, before a row added by hand is taken over', () => {
    expect(answerers([], [route({})], [source()])).toHaveLength(1)
  })
  it('still says what a row that is nobody’s is', () => {
    const who = answerers([], [route({ upstream: 'azure/a' }), route({ upstream: 'azure/b' })], [])
    expect(names(who)).toEqual([['azure', '2 models']])
  })
  it('is read from LiteLLM where the sources are not known', () => {
    expect(names(answerers([], [mine], null))).toEqual([['Vercel AI Gateway', '1 model']])
  })
})

describe('a source in words', () => {
  it('says how it is', () => {
    const says = (own: Partial<Source>) => stateOf(source(own)).says
    expect(says({})).toBe('Answers')
    expect(says({ on: false })).toBe('Turned off')
    expect(says({ followedAt: null })).toBe('Getting ready')
    expect(says({ followedAt: null, on: false })).toBe('Being turned off')
    expect(says({ problem: 'No key.' })).toBe('Something is wrong')
    expect(says({ leaving: true, problem: 'No key.' })).toBe('Being removed')
  })
  it('says which models', () => {
    const some = (...ids: string[]) =>
      modelsOf({ every: false, chosen: ids.map((id) => ({ id, name: `x/${id}` })) })
    expect(some('openai/gpt-6-luna')).toBe('gpt-6-luna')
    expect(some('a', 'b', 'c')).toBe('3 models')
  })
  it('says who loses it, and nothing when nobody does', () => {
    const cost = (own: Partial<Source>) => costOf(source(own), (k) => k.toUpperCase())
    const uses = (...keys: string[]) => keys.map((key) => ({ key, models: ['m'] }))
    expect(cost({})).toBeNull()
    expect(cost({ users: uses('a'), on: false })).toBeNull()
    expect(cost({ users: uses('a') })).toMatch(/^A uses it/)
    expect(cost({ users: uses('a', 'b', 'c', 'c') })).toMatch(/^A, B and C use it/)
    expect(cost({ users: null })).toMatch(/did not say/)
  })
})

describe('choosing its models', () => {
  const models = [
    { id: 'openai/gpt-6-luna', name: 'GPT-6 Luna', mode: 'chat' },
    { id: 'nvidia/nemotron-3.5', name: 'Nemotron 3.5', mode: 'chat' },
  ]
  it('keeps a chosen one its source does not name any more', () => {
    const list = choices(models, [
      { id: 'old/one' },
      { id: 'openai/gpt-6-luna' },
      { id: 'old/one' },
    ])
    expect(list.map((m) => m.id)).toEqual(['openai/gpt-6-luna', 'nvidia/nemotron-3.5', 'old/one'])
  })
  it('begins with what apps use, and says who loses one that goes', () => {
    const used = source({
      users: [{ key: 'app', models: ['vercel_ai_gateway/a/one', 'fast', 'vercel_ai_gateway/*'] }],
      chosen: [{ id: 'b/two', name: 'fast' }],
    })
    expect([...chosenNow(used)].sort()).toEqual(['a/one', 'b/two'])
    expect(lostBy(used, { every: false, chosen: chosenNow(used) })).toEqual([])
    expect(lostBy(used, { every: false, chosen: new Set(['a/one']) })).toEqual([
      { key: 'app', models: ['b/two'] },
    ])
    expect(lostBy(used, { every: true, chosen: new Set() })).toEqual([])
  })
  it('finds by any of its words', () => {
    const ids = (find: string) => found(models, find).map((m) => m.id)
    expect(ids('')).toHaveLength(2)
    expect(ids(' luna GPT')).toEqual(['openai/gpt-6-luna'])
    expect(ids('nvidia 3.5')).toEqual(['nvidia/nemotron-3.5'])
    expect(ids('claude')).toEqual([])
  })
  it('names an address by its own word', () => {
    expect(nameFrom('https://models.example.com/v1')).toBe('Example')
    expect(nameFrom('http://desk.lan:8080')).toBe('Desk')
    expect(nameFrom('http://10.0.0.4:8080')).toBe('')
    expect(nameFrom('not one')).toBe('')
  })
})
