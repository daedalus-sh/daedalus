import { describe, expect, it } from 'vitest'
import type { ControllerClient } from '../../host/controller/client'
import { ControllerError } from '../../host/controller/wire'
import { moduleCall } from './call'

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
