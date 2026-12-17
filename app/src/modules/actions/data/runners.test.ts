import { expect, it, vi } from 'vitest'
import { runnerHost } from './runners'

it('uses the controller identity, and preserves unknowns', async () => {
  const call = vi
    .fn()
    .mockResolvedValueOnce({
      hostname: 'local',
      os: { os: 'macos', arch: 'aarch64' },
      version: 'fixture',
    })
    .mockRejectedValueOnce(new Error('unavailable'))
  const ctx = { controller: { call } } as unknown as Parameters<typeof runnerHost>[0]
  expect(await runnerHost(ctx)).toEqual({
    name: 'local',
    os: 'macos',
    arch: 'aarch64',
    online: true,
    agentVersion: 'fixture',
  })
  expect(call).toHaveBeenCalledWith('system.info')
  expect(await runnerHost(ctx)).toEqual({
    name: 'this box',
    os: 'unknown',
    arch: 'unknown',
    online: null,
    agentVersion: null,
  })
  expect(call).toHaveBeenCalledTimes(2)
})
