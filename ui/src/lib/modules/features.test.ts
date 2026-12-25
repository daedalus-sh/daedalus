import { describe, expect, it } from 'vitest'
import type { ModuleSwitch } from '../module-switch'
import type { AliasView, FeatureDef, FeatureMachine, Placement } from '../operation-types'
import {
  aliasState,
  assignable,
  awayWords,
  computersOf,
  featurePatch,
  servingOffer,
  whyNot,
  withComputer,
} from './features'

const feature = (id: string, key: string, dflt: boolean): FeatureDef => ({
  id,
  label: id,
  scope: 'machine',
  key,
  default: dflt,
  module: null,
  enabled: null,
  entries: [],
})

const machine: FeatureMachine = {
  id: '0123456789abcdef',
  name: 'Desk',
  os: 'windows',
  connected: true,
  lastSeen: null,
  allow: null,
  features: {},
  providers: { lemonade: { port: 8000, offer: true, pin: { version: 'v1' } } },
  integrations: { other: false },
}

const target = (machine: string) => ({ machine, kind: 'lemonade', model: 'Qwen3-8B-GGUF' })
const offer = (m: string, over: Partial<AliasView['offers'][number]> = {}) => ({
  ...target(m),
  offered: true,
  offer: true,
  downloaded: true,
  reachable: true,
  reportedAt: '2026-12-20T10:00:00Z',
  refused: false,
  ...over,
})
const view = (over: Partial<AliasView>): AliasView => ({
  alias: 'qwen3-8b',
  revision: 0,
  binding: null,
  pending: false,
  chosen: null,
  active: null,
  conflict: null,
  offers: [offer('a'), offer('b')],
  computers: [],
  last: null,
  ...over,
})
const gateway = (enabled: boolean): Placement['gateway'] => ({
  module: 'litellm',
  enabled,
  configured: enabled,
  error: null,
  lastSync: null,
  chooses: true,
})
const litellm = (desired: boolean): ModuleSwitch => ({
  id: 'litellm',
  running: false,
  desired,
  switched: true,
  structural: false,
  containers: [],
  hostnames: [],
  web: [],
})

describe('a feature override', () => {
  it('sets one integration and leaves the others', () => {
    const one = feature('sample', 'integrations.sample', true)
    expect(featurePatch(one, machine, false)).toEqual({
      id: machine.id,
      set: { integrations: { other: false, sample: false } },
      unset: [],
    })
    const only = { ...machine, integrations: { sample: false } }
    expect(featurePatch(one, only, null)).toEqual({
      id: machine.id,
      set: {},
      unset: ['integrations'],
    })
  })

  it('sets and resets a policy key', () => {
    expect(featurePatch(feature('runners', 'runners', false), machine, true)).toEqual({
      id: machine.id,
      set: { runners: true },
      unset: [],
    })
    expect(featurePatch(feature('runners', 'runners', false), machine, null)).toEqual({
      id: machine.id,
      set: {},
      unset: ['runners'],
    })
  })

  it('writes model hosting into the provider, keeping the rest', () => {
    const hosting = feature('model-hosting', 'providers.lemonade.offer', false)
    expect(featurePatch(hosting, machine, null)).toEqual({
      id: machine.id,
      set: { providers: { lemonade: { port: 8000, pin: { version: 'v1' } } } },
      unset: [],
    })
    expect(featurePatch(hosting, { ...machine, providers: {} }, false)).toEqual({
      id: machine.id,
      set: { providers: { lemonade: { offer: false } } },
      unset: [],
    })
    // The machine's own record is not changed by the preview.
    expect(machine.providers.lemonade?.offer).toBe(true)
  })

  it('turns Santree on only through its confirmation', () => {
    const santree = feature('santree', 'santree', false)
    expect(featurePatch(santree, machine, true)).toBe('confirm')
    expect(featurePatch(santree, machine, false)).toMatchObject({ set: { santree: false } })
    expect(featurePatch({ ...santree, key: null }, machine, true)).toBeNull()
  })
})

const nth = (v: AliasView, i: number) => {
  const o = v.offers[i]
  if (o === undefined) throw new Error(String(i))
  return o
}

describe('an alias row', () => {
  it('waits on an Apply when the gateway is on only in the draft', () => {
    expect(aliasState(view({}), gateway(false), [litellm(true)])).toBe('pending-apply')
    expect(aliasState(view({}), gateway(false), [litellm(false)])).toBe('no-gateway')
  })

  it('serves, moves, keeps an offline holder, and leaves a conflict to the operator', () => {
    const a = target('a')
    expect(
      aliasState(view({ chosen: a, active: { target: a, upstream: 'x' } }), gateway(true), []),
    ).toBe('serving')
    expect(
      aliasState(
        view({ chosen: target('b'), active: { target: a, upstream: 'x' } }),
        gateway(true),
        [],
      ),
    ).toBe('moving')
    const asleep = view({ active: { target: a, upstream: 'x' } })
    expect(aliasState(asleep, gateway(true), [])).toBe('unavailable')
    expect(servingOffer(asleep)?.reportedAt).toBe('2026-12-20T10:00:00Z')
    expect(aliasState(view({ conflict: 'multiple offers' }), gateway(true), [])).toBe('conflict')
    expect(aliasState(view({ offers: [] }), gateway(true), [])).toBe('unassigned')
  })

  it('offers only machines that can take it', () => {
    const v = view({
      chosen: target('a'),
      offers: [
        offer('a'),
        offer('b', { refused: true }),
        offer('c', { offered: false }),
        offer('d'),
      ],
    })
    // The one that answers by itself can be named too: only a named one can be joined by others.
    expect(assignable(v).map((o) => o.machine)).toEqual(['a', 'd'])
    const given = { machine: 'a', kind: 'lemonade', model: 'Qwen3-8B-GGUF', revision: 1 }
    expect(assignable({ ...v, binding: given }).map((o) => o.machine)).toEqual(['d'])
    const computers = [{ ...target('d'), not: null, waking: null }]
    expect(assignable({ ...v, binding: given, computers }).map((o) => o.machine)).toEqual(['a'])
    expect(whyNot(nth(v, 1))).toBe('refused there')
    expect(whyNot(nth(v, 2))).toBe('models are off there')
    expect(whyNot(nth(v, 3))).toBeNull()
  })

  it('adds a computer once, with one model', () => {
    const v = view({ computers: [{ ...target('a'), not: null, waking: null }] })
    const all = withComputer(computersOf(v), target('b'))
    expect(all).toEqual([target('a'), target('b')])
    const other = { ...target('a'), model: 'other' }
    expect(withComputer(all, other)).toEqual([other, target('b')])
  })

  it('says what happens while none can answer', () => {
    const none = (not: string, more: object = {}) =>
      view({
        binding: { ...target('a'), revision: 1, ...more },
        computers: [{ ...target('a'), not, waking: null }],
      })
    expect(awayWords(view({}))).toBe('Its computer is away')
    expect(awayWords(none('is asleep or away'))).toBe('No computer is awake')
    expect(awayWords(none('does not have the model'))).toBe('No computer can answer')
    expect(awayWords(none('is asleep or away', { wake: true }))).toMatch(/wakes one/)
    expect(awayWords(none('does not have the model', { wake: true }))).toBe(
      'No computer can answer',
    )
    expect(awayWords(none('is asleep or away', { outside: 'large' }))).toMatch(/paid/)
  })
})
