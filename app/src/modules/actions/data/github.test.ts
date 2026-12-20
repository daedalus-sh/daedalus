import { describe, expect, it, vi } from 'vitest'
import type { Ctx } from '../../../core/ctx'
import type { ActionsReader } from '../../../core/github-app'
import { str } from '../../../lib/contract/decode'
import { ENGINE_REPO } from '../../../lib/engine'
import { ghRead, knownRepos, remembered } from './github'

vi.mock('../../../host/registered-apps', () => ({
  registeredAppNames: async () => ['blog', 'daedalus'],
}))
vi.mock('../../../core/offbox', () => ({
  listExternalApps: async (ctx: Ctx) =>
    ctx.site.owner === 'trusted' ? [{ repo: ENGINE_REPO }] : [],
}))
vi.mock('../../../core/github-app', () => ({
  otherInstallations: async (ctx: Ctx) => ({
    data: ctx.site.owner === 'trusted' ? [{ state: 'ok', account: { login: 'daedalus-sh' } }] : [],
  }),
}))

describe('Actions repository identity', () => {
  it('uses the canonical engine once even with a legacy app and explicit project', async () => {
    const repos = await knownRepos({ site: { owner: 'trusted' } } as Ctx)
    expect(repos.map((r) => [r.kind, r.fullName])).toEqual([
      ['app', 'trusted/blog'],
      ['engine', ENGINE_REPO],
    ])
  })

  it('does not infer an engine installation from a local service name', async () => {
    const repos = await knownRepos({ site: { owner: 'other' } } as Ctx)
    expect(repos.map((r) => r.fullName)).toEqual(['other/blog'])
  })
})

it('invalidates a warm job cache when installation authority changes', async () => {
  const path = '/repos/org/a/actions/runs'
  const app = vi.fn(async () => ({ status: 200, error: null, body: 'ok' }))
  const a = { app, generation: 'first' } as unknown as ActionsReader
  const b = { ...a, generation: 'next' }
  expect((await ghRead(a, path, str, 100, 50)).value).toBe('ok')
  expect(remembered(a, path, 51)).toBe(true)
  expect(remembered(a, path, 49)).toBe(false)
  expect(remembered(b, path, 51)).toBe(false)
  await ghRead(b, path, str, 100, 51)
  expect(app).toHaveBeenCalledTimes(2)
})

it('does not count a missing runs page as readable', async () => {
  const reader = {
    generation: 'denied',
    app: async () => ({ status: 404, error: null }),
  } as unknown as ActionsReader
  expect((await ghRead(reader, '/repos/org/a/actions/runs', str)).access).toBe('denied')
  expect((await ghRead(reader, '/repos/org/a/contents/.github/workflows', str)).access).toBe('app')
})
