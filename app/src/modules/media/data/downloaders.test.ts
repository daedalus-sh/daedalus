import { expect, it, vi } from 'vitest'
import type { Ctx } from '../../../core/ctx'
import { loadDownloads } from './downloaders'

vi.mock('../../../host/contract/domains/publishing', () => ({
  publishingFacts: async () => ({ vpnEgress: [] }),
}))
vi.mock('../../../lib/dashboard/github', () => ({ EMPTY_GAP: {}, versionGap: async () => ({}) }))
vi.mock('../../../lib/dashboard/images', () => ({
  imageVersion: async () => ({ version: null }),
  imageTag: async () => null,
}))
vi.mock('../../../lib/http', () => ({ getJson: async () => null, getText: async () => null }))

it.each([['shelfmark'], ['metube'], ['downloads']])(
  'avoids reading absent download clients with only %s',
  async (only) => {
    const resolve = (id: string) => {
      if (id !== only) throw Error(id)
      return 'https://example.invalid'
    }
    const scalar = vi.fn()
    const ctx = {
      prom: { scalar },
      hosts: { service: resolve, base: resolve },
      modules: { enabled: (id: string) => id === only },
    } as unknown as Ctx
    const data = await loadDownloads(ctx)
    expect(data.available).toEqual({
      qbt: false,
      nzb: false,
      metube: only === 'metube',
      shelfmark: only === 'shelfmark',
    })
    expect(data.shelfmark.mcp.enabled).toBe(false)
    const selected = await loadDownloads({
      ...ctx,
      prom: { ...ctx.prom, controllerMetric: 'downloaders' },
    })
    expect(selected).toMatchObject({ metricsState: 'pending', metricsJob: null, vpn: { up: null } })
    expect(scalar).not.toHaveBeenCalled()
  },
)
