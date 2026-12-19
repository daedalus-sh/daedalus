import { expect, it, vi } from 'vitest'
import { refreshRunnerPins } from './release'

const mocks = vi.hoisted(() => ({
  rust: vi.fn(),
  legacy: vi.fn(),
  sync: vi.fn(),
  name: 'actions-runner-osx-arm64-2.330.0.tar.gz',
}))
vi.mock('../machines-door', () => ({ machinesAtController: () => true, machinesWrite: mocks.rust }))
vi.mock('../controller/nodes', () => ({ requestDesiredSync: mocks.sync }))
vi.mock('../../lib/repo/nodes', () => ({
  allNodeRows: async () => [
    { id: 'node', state: 'approved', os: 'macos', arch: 'arm64', policy: { runners: true } },
  ],
  writePolicy: mocks.legacy,
}))
vi.mock('../../lib/dashboard/github', () => ({
  releases: async () => [
    {
      tag_name: 'v2.330.0',
      assets: [
        {
          name: mocks.name,
          size: 90_000_000,
          digest: 'sha256:' + 'a'.repeat(64),
          browser_download_url:
            'https://github.com/actions/runner/releases/download/v2.330.0/' + mocks.name,
        },
      ],
    },
  ],
}))

it('uses the Rust registry for runner pins and never falls back on a refusal', async () => {
  const ctx = {} as Parameters<typeof refreshRunnerPins>[0]
  mocks.rust
    .mockResolvedValueOnce(true)
    .mockResolvedValueOnce(false)
    .mockRejectedValueOnce(new Error('paused'))
  expect((await refreshRunnerPins(ctx)).moved).toEqual(['node'])
  expect(mocks.rust).toHaveBeenCalledWith('runner_pin', {
    id: 'node',
    pin: expect.objectContaining({ version: 'v2.330.0', sha256: 'a'.repeat(64) }),
  })
  expect((await refreshRunnerPins(ctx)).moved).toEqual([])
  await expect(refreshRunnerPins(ctx)).rejects.toThrow('paused')
  expect(mocks.sync).toHaveBeenCalledTimes(1)
  expect(mocks.legacy).not.toHaveBeenCalled()
})
