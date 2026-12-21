import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { Ctx } from '../core/ctx'
import type { SyncSummary } from './gateway-sync'

// The controller runs the sync (wave 6.3.4); this process only asks its
// `gateway.sync`, so LiteLLM's model list has one writer.

const asked: unknown[][] = []
let answer: () => Promise<{ summary: SyncSummary | null }> = async () => ({ summary: null })

// The controller, handed out the one way: as a Ctx's.
const controller = {
  call: (...args: unknown[]) => {
    asked.push(args)
    return answer()
  },
}
vi.mock('../core/ctx', () => ({ makeCtx: async () => ({ controller }) }))

const summary: SyncSummary = {
  at: 1_766_000_000_000,
  created: ['qwen3'],
  updated: [],
  deleted: [],
  kept: [],
  skipped: [],
  error: null,
}
// Nothing but the controller may be read.
const ctx = new Proxy({} as Ctx, {
  get: (_, k) => {
    if (k === 'controller') return controller
    throw new Error('the sync read more than the controller')
  },
})

beforeEach(() => {
  asked.length = 0
  answer = async () => ({ summary })
})

describe('the gateway sync, at the controller', () => {
  it('"sync now" asks the controller and waits past its five minutes', async () => {
    const { syncGateway } = await import('./gateway-sync')
    expect(await syncGateway(ctx)).toEqual(summary)
    expect(asked).toEqual([['gateway.sync', { mode: 'now' }, { waitMs: 305_000 }]])
  })

  it('a run the controller did not make in time, or a refusal, reads as a failed sync', async () => {
    const { syncGateway } = await import('./gateway-sync')
    answer = async () => ({ summary: null })
    expect((await syncGateway(ctx)).error).toBe('the controller did not run the sync in time')
    answer = async () => {
      throw new Error('Rust does not own the machines now')
    }
    const failed = await syncGateway(ctx)
    expect(failed.error).toBe('Rust does not own the machines now')
    expect(failed.created).toEqual([])
  })

  it('a request goes to the controller at once', async () => {
    const { requestGatewaySync } = await import('./gateway-sync')
    requestGatewaySync()
    await vi.waitFor(() =>
      expect(asked).toEqual([['gateway.sync', { mode: 'request' }, undefined]]),
    )
  })

  it('the last summary is the controller’s; one it cannot give reads as none', async () => {
    const { readLastGatewaySync } = await import('./gateway-sync')
    expect(await readLastGatewaySync(ctx)).toEqual(summary)
    expect(asked).toEqual([['gateway.sync', { mode: 'last' }, undefined]])
    answer = async () => {
      throw new Error('down')
    }
    expect(await readLastGatewaySync(ctx)).toBeNull()
  })
})
