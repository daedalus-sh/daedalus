import { afterEach, expect, it, vi } from 'vitest'
import type { Ctx } from '../../../core/ctx'
import { loadProwlarr } from './indexer'
import { loadArr } from './wanted'

vi.mock('../../../lib/dashboard/github', () => ({ versionGap: async () => ({}) }))
vi.mock('../../../lib/dashboard/images', () => ({ imageVersion: async () => null }))

afterEach(() => {
  vi.unstubAllGlobals()
})

it('keeps each media credential on its own requests, out of URLs and redirects', async () => {
  const calls: Record<string, number> = {}
  const request = vi.fn(
    async (_url: string, _init: RequestInit) => new Response(null, { status: 302 }),
  )
  vi.stubGlobal('fetch', request)
  const ctx = {
    hosts: { service: (name: string) => 'http://' + name },
    secret: (key: string) => 'fixture-' + key,
  } as unknown as Ctx
  await Promise.all([loadProwlarr(ctx), loadArr('sonarr', ctx), loadArr('radarr', ctx)])
  for (const [raw, init] of request.mock.calls) {
    const url = new URL(raw)
    expect(raw).not.toContain('fixture-')
    expect(url.searchParams.has('apikey')).toBe(false)
    expect(init.redirect).toBe('manual')
    expect(new Headers(init.headers).get('X-Api-Key')).toBe(
      'fixture-' + url.hostname.toUpperCase() + '_API_KEY',
    )
    calls[url.hostname] = (calls[url.hostname] ?? 0) + 1
  }
  expect(calls).toEqual({ prowlarr: 4, sonarr: 8, radarr: 8 })
})
