import { describe, expect, it, vi } from 'vitest'
import type { Ctx } from '../../../core/ctx'
import { ENGINE_REPO } from '../../../lib/engine'
import { knownRepos } from './github'

vi.mock('../../../lib/repo/apps', () => ({ listAppNames: async () => ['blog', 'daedalus'] }))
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
