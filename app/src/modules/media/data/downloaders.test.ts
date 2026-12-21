import { beforeEach, expect, it, vi } from 'vitest'
import type { Ctx } from '../../../core/ctx'
import { loadDownloads } from './downloaders'

const box = vi.hoisted(() => ({
  exits: [] as unknown[],
  modules: [] as { id: string; containers: string[] }[],
}))

vi.mock('../../../host/contract/domains/publishing', () => ({
  publishingFacts: async () => ({ vpnEgress: box.exits }),
}))
vi.mock('../../../core/site/switches', () => ({ moduleSwitches: async () => box.modules }))
vi.mock('../../../lib/dashboard/github', () => ({ EMPTY_GAP: {}, versionGap: async () => ({}) }))
vi.mock('../../../lib/dashboard/images', () => ({ imageTag: async () => null }))

beforeEach(() => {
  box.exits = []
  box.modules = []
})

const ctxWith = (on: readonly string[]) =>
  ({
    prom: { scalar: vi.fn() },
    hosts: {
      hc: 'http://host',
      service: (id: string) => {
        throw Error(id)
      },
      base: (id: string) => {
        if (!on.includes(id)) throw Error(id)
        return 'https://example.invalid'
      },
    },
    modules: { enabled: (id: string) => on.includes(id) },
  }) as unknown as Ctx

it.each([[['metube']], [['downloads']], [[]]])('asks no service, with %j', async (on: string[]) => {
  const ctx = ctxWith(on)
  const data = await loadDownloads(ctx)
  expect(data.available).toEqual({ metube: on.includes('metube') })
  expect(data).toMatchObject({
    metricsState: 'pending',
    metricsJob: null,
    vpnExit: null,
    vpn: { up: null, country: null, port: null },
  })
  expect(ctx.prom.scalar).not.toHaveBeenCalled()
})

it("finds the tunnel from the containers of the tab's modules, never by name", async () => {
  box.modules = [
    { id: 'downloads', containers: ['vpn-owner', 'client'] },
    { id: 'elsewhere', containers: ['other'] },
  ]
  const exit = (job: string, tenants: string[]) => ({
    container: job,
    exporter: '',
    job,
    control: { via: 'host', port: 8000 },
    portForwarding: job === 'tunnel-a',
    tenants,
  })
  box.exits = [exit('tunnel-a', ['client']), exit('tunnel-b', ['other'])]
  // The services reader is told which exit to ask, never how to reach it.
  expect(await loadDownloads(ctxWith(['downloads', 'elsewhere']))).toMatchObject({
    metricsJob: 'tunnel-a',
    vpnExit: { container: 'tunnel-a', portForwarding: true },
  })
  // A module off takes its containers with it.
  expect(await loadDownloads(ctxWith(['elsewhere']))).toMatchObject({ metricsJob: null })
  // Two exits between the tab's containers is no answer.
  box.exits = [exit('tunnel-a', ['client']), exit('tunnel-c', ['vpn-owner'])]
  expect(await loadDownloads(ctxWith(['downloads']))).toMatchObject({ metricsJob: null })
})
