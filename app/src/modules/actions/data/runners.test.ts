import { expect, it, vi } from 'vitest'
import { runnerHost } from './runners'

it('uses the controller identity even with remote scrapes, and preserves unknowns', async () => {
  const vector = vi.fn(async () => [{ metric: { machine: 'x86_64', nodename: 'other' } }])
  const call = vi
    .fn()
    .mockResolvedValueOnce({
      hostname: 'local',
      os: { os: 'macos', arch: 'aarch64' },
      version: 'fixture',
    })
    .mockRejectedValueOnce(new Error('unavailable'))
  const ctx = (enabled: boolean) =>
    ({
      controller: { call },
      prom: { vector },
      env: () => (enabled ? '1' : undefined),
    }) as unknown as Parameters<typeof runnerHost>[0]
  expect(await runnerHost(ctx(true))).toEqual({
    name: 'local',
    os: 'macos',
    arch: 'aarch64',
    online: true,
    agentVersion: 'fixture',
  })
  expect(call).toHaveBeenCalledWith('system.info')
  expect(await runnerHost(ctx(true))).toEqual({
    name: 'this box',
    os: 'unknown',
    arch: 'unknown',
    online: null,
    agentVersion: null,
  })
  expect(vector).not.toHaveBeenCalled()
  expect(await runnerHost(ctx(false))).toMatchObject({ name: 'other', arch: 'x86_64' })
  expect(call).toHaveBeenCalledTimes(2)
})
