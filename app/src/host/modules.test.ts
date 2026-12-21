import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { Ctx } from '../core/ctx'
import { EMPTY_GAP } from '../lib/dashboard/github'
import type { ModuleManifest } from '../lib/modules/manifest'
import type { PageMeta } from '../lib/modules/pages'
import { defineLoader } from '../lib/modules/tabs'

const owned = new Set<string>()
const calls: unknown[] = []

vi.mock('../core/bridge', () => ({ controllerInput: (id: string) => owned.has(id) }))
vi.mock('../lib/modules/call', () => ({
  moduleCall: async (_ctx: unknown, module: string, call: string, inputs?: unknown) => {
    calls.push([module, call, inputs])
    return { answered: call }
  },
}))

const { loadSlice } = await import('./modules')
const ctx = {
  env: (name: string) => (name === 'X_VERSION' ? '9.9.9' : name === 'X_REV' ? 'abc' : undefined),
  modules: { state: (m: string) => (m === 'on' ? 'on' : 'off') },
  hosts: { base: (app: string) => `http://${app}:80` },
} as unknown as Ctx

beforeEach(() => {
  owned.clear()
  calls.length = 0
})

describe('a module page’s slice', () => {
  it('runs `load` over the module’s own calls', async () => {
    const fields = await loadSlice(
      'fed',
      { load: async (call) => ({ info: await call('info', { day: 'x' }) }) },
      ctx,
    )
    expect(calls).toEqual([['fed', 'info', { day: 'x' }]])
    expect(fields).toEqual({ info: { answered: 'info' } })
  })

  it('dials nothing while the controller fills its input, and says so', async () => {
    owned.add('home.photos.fed')
    const fields = await loadSlice(
      'fed',
      {
        input: 'home.photos.fed',
        load: async (call, meta) => ({ version: await call('version'), owned: meta.owned }),
      },
      ctx,
    )
    expect(calls).toEqual([])
    expect(fields).toEqual({ version: null, owned: true })
  })

  it('hands the facts no call gives: base URL, *_VERSION and the empty gap', async () => {
    let meta: PageMeta | undefined
    await loadSlice(
      'fed',
      {
        load: async (_call, m) => {
          meta = m
          return {}
        },
      },
      ctx,
    )
    expect(meta?.base('open')).toBe('http://open:80')
    expect(meta?.env('X_VERSION')).toBe('9.9.9')
    expect(meta?.env('X_REV')).toBe('abc')
    expect(meta?.env('Y_VERSION')).toBeNull()
    expect(() => meta?.env('API_KEY')).toThrow(/only \*_VERSION and \*_REV/)
    expect(meta?.enabled('on')).toBe(true)
    expect(meta?.enabled('off')).toBe(false)
    expect(meta?.emptyGap).toEqual(EMPTY_GAP)
  })

  it("reads no release or commit gap: the controller's feed reader fills them (6.2.4)", async () => {
    let meta: PageMeta | undefined
    await loadSlice(
      'fed',
      {
        load: async (_call, m) => {
          meta = m
          return {}
        },
      },
      ctx,
    )
    expect(meta).toBeDefined()
    expect(Object.keys(meta ?? {})).not.toContain('gap')
    expect(Object.keys(meta ?? {})).not.toContain('commits')
  })
})

describe('a category loader beside module pages', () => {
  const manifest = {
    id: 'demo',
    tabs: [
      { id: 'one', label: 'One' },
      { id: 'two', label: 'Two' },
    ],
  } as unknown as ModuleManifest & {
    tabs: readonly [{ id: 'one'; label: string }, { id: 'two'; label: string }]
  }

  it('still feeds the tabs it keeps, and says it does not feed the ones pages feed', async () => {
    const load = defineLoader<typeof manifest, { one: { a: number }; two: object }, 'two'>(
      manifest,
      { one: async () => ({ a: 1 }) },
      ['two'],
    )
    expect(load.covers('one')).toBe(true)
    expect(load.covers('two')).toBe(false)
    expect(await load('one', ctx)).toEqual({ tab: 'one', a: 1 })
  })
})
