import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { Ctx } from '../core/ctx'
import { EMPTY_GAP } from '../lib/dashboard/github'

const owned = new Set<string>()
const calls: unknown[] = []

vi.mock('../core/bridge', () => ({ controllerInput: (id: string) => owned.has(id) }))
vi.mock('../lib/modules/call', () => ({
  moduleCall: async (_ctx: unknown, module: string, call: string, inputs?: unknown) => {
    calls.push([module, call, inputs])
    return { answered: call }
  },
}))
vi.mock('../lib/dashboard/image-repos', () => ({
  curatedReleaseSource: (module: string) => (module === 'fed' ? { repo: 'o/fed' } : null),
}))
vi.mock('../lib/dashboard/github', async (actual) => ({
  ...(await actual<typeof import('../lib/dashboard/github')>()),
  versionGap: async (repo: string, running: string | null) => ({
    ...EMPTY_GAP,
    installed: running,
    note: repo,
  }),
}))

const { loadPage } = await import('./modules')
const ctx = {} as Ctx

beforeEach(() => {
  owned.clear()
  calls.length = 0
})

describe('a module page’s data', () => {
  it('runs `load` over the module’s own calls, and answers the tab beside its fields', async () => {
    const data = await loadPage(
      'fed',
      { load: async (call) => ({ info: await call('info', { day: 'x' }) }) },
      ctx,
      'photos',
    )
    expect(calls).toEqual([['fed', 'info', { day: 'x' }]])
    expect(data).toEqual({ info: { answered: 'info' }, tab: 'photos' })
  })

  it('adds the release gap of the version it answers, from the module’s feed', async () => {
    const data = await loadPage('fed', { load: async () => ({ version: '1.2.3' }) }, ctx, 't')
    expect(data).toMatchObject({ version: '1.2.3', gap: { installed: '1.2.3', note: 'o/fed' } })
  })

  it('answers an empty gap for a module with no release feed', async () => {
    const data = await loadPage('bare', { load: async () => ({ version: null }) }, ctx, 't')
    expect(data).toMatchObject({ gap: { ...EMPTY_GAP, installed: null } })
  })

  it('dials nothing while the controller fills its input', async () => {
    owned.add('home.photos.fed')
    const data = await loadPage(
      'fed',
      {
        input: 'home.photos.fed',
        load: async (call) => ({ version: await call('version'), pending: 'pending' }),
      },
      ctx,
      't',
    )
    expect(calls).toEqual([])
    expect(data).toEqual({ version: null, pending: 'pending', gap: EMPTY_GAP, tab: 't' })
  })
})
