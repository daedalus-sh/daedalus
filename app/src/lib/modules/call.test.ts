import { describe, expect, it } from 'vitest'
import type { ControllerClient } from '../../host/controller/client'
import { ControllerError } from '../../host/controller/wire'
import { IN_FLIGHT, moduleCall } from './call'

function ctxOf(call: (...args: unknown[]) => Promise<unknown>) {
  return { controller: { call } as unknown as ControllerClient }
}

describe('moduleCall', () => {
  it('asks the controller for the declared call and answers its value', async () => {
    const asked: unknown[] = []
    const ctx = ctxOf(async (...args) => {
      asked.push(args)
      return { value: { version: '1.2.3' } }
    })
    expect(await moduleCall(ctx, 'grocy', 'info', { day: '2026-12-17' })).toEqual({
      version: '1.2.3',
    })
    expect(asked).toEqual([
      [
        'modules.call',
        { module: 'grocy', call: 'info', inputs: { day: '2026-12-17' } },
        { waitMs: 12_000 },
      ],
    ])
  })

  it('reads an unanswered call as null', async () => {
    const ctx = ctxOf(async () => {
      throw new ControllerError('unreachable', 'no controller')
    })
    expect(await moduleCall(ctx, 'grocy', 'info')).toBeNull()
  })

  it('throws on a call that is not declared', async () => {
    const ctx = ctxOf(async () => {
      throw new ControllerError('bad_request', '`grocy.nope` is not declared')
    })
    await expect(moduleCall(ctx, 'grocy', 'nope')).rejects.toThrow('not declared')
  })
})

describe('moduleCall in flight', () => {
  it('keeps at most IN_FLIGHT calls at the reader, and answers every one', async () => {
    let now = 0
    let most = 0
    const ctx = ctxOf(async () => {
      now += 1
      most = Math.max(most, now)
      await new Promise((r) => setTimeout(r, 5))
      now -= 1
      return { value: 'ok' }
    })
    const all = await Promise.all(
      Array.from({ length: 9 }, (_, i) => moduleCall(ctx, 'tv', `c${i}`)),
    )
    expect(all).toEqual(Array(9).fill('ok'))
    expect(most).toBe(IN_FLIGHT)
  })

  it('frees its slot when a call fails', async () => {
    const ctx = ctxOf(async () => {
      throw new ControllerError('unreachable', 'no controller')
    })
    const all = await Promise.all(Array.from({ length: 6 }, () => moduleCall(ctx, 'tv', 'x')))
    expect(all).toEqual(Array(6).fill(null))
    const ok = ctxOf(async () => ({ value: 1 }))
    expect(await moduleCall(ok, 'tv', 'y')).toBe(1)
  })
})
