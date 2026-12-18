import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { Ctx } from '../core/ctx'
import type { SyncSummary } from './gateway-sync'

// Wave 6.3.4 (dormant): once the controller owns the machines, this process
// never runs the sync. It asks the controller's `gateway.sync`, so LiteLLM's
// model list has one writer.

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
// The local run would read the rest; at the controller it must not.
const ctx = new Proxy({} as Ctx, {
  get: (_, k) => {
    if (k === 'controller') return controller
    throw new Error('the local sync ran')
  },
})

beforeEach(() => {
  vi.stubEnv('DAEDALUS_MACHINES_OWNER', 'rust')
  asked.length = 0
  answer = async () => ({ summary })
})
afterEach(() => {
  vi.unstubAllEnvs()
  vi.useRealTimers()
})

describe('the gateway sync while the controller owns the machines', () => {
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

  it('a request goes to the controller at once, and no timer starts here', async () => {
    vi.useFakeTimers()
    const { ensureGatewaySync, requestGatewaySync } = await import('./gateway-sync')
    requestGatewaySync()
    ensureGatewaySync()
    await vi.runAllTimersAsync()
    expect(asked).toEqual([['gateway.sync', { mode: 'request' }, undefined]])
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

  it('at node, the last summary stays this process’s own', async () => {
    vi.stubEnv('DAEDALUS_MACHINES_OWNER', 'node')
    const { readLastGatewaySync } = await import('./gateway-sync')
    expect(await readLastGatewaySync(ctx)).toBeNull()
    expect(asked).toEqual([])
  })
})
