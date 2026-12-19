import { afterEach, expect, it, vi } from 'vitest'
import { DeployPaused, DeployUncertain, deployAction, deployEffect } from './deploy-gate'

const sql = vi.hoisted(() => vi.fn())
vi.mock('../../host/db', () => ({ sql }))
afterEach(() => {
  vi.unstubAllEnvs()
  vi.restoreAllMocks()
  sql.mockReset()
})
it('admits legacy Apply and releases the exact recorded generation and activity', async () => {
  vi.stubEnv('DAEDALUS_DEPLOY_GENERATION', '1')
  const work = vi.fn(async () => true)
  expect(await deployAction('apply', work)).toBe(true)
  expect(work).toHaveBeenCalledTimes(1)
  expect(sql).toHaveBeenCalledTimes(2)
  expect(sql.mock.calls[0]?.slice(1)).toEqual(sql.mock.calls[1]?.slice(1))
})
it('refuses unavailable admission before any work', async () => {
  vi.stubEnv('DAEDALUS_DEPLOY_GENERATION', '1')
  sql.mockRejectedValueOnce(new Error('unavailable'))
  const work = vi.fn(async () => true)
  await expect(deployAction('scheduler', work)).rejects.toThrow(DeployPaused)
  expect(work).not.toHaveBeenCalled()
})
it('holds an uncertain dispatch until explicitly reconciled', async () => {
  vi.stubEnv('DAEDALUS_DEPLOY_GENERATION', '1')
  await expect(
    deployEffect('register', async () => {
      throw new Error('lost')
    }),
  ).rejects.toThrow(DeployUncertain)
  expect(sql).toHaveBeenCalledTimes(1)
})
it('never repeats work after losing the release acknowledgement', async () => {
  vi.stubEnv('DAEDALUS_DEPLOY_GENERATION', '1')
  vi.spyOn(console, 'warn').mockImplementation(() => undefined)
  sql.mockResolvedValueOnce([]).mockRejectedValueOnce(new Error('lost'))
  const work = vi.fn(async () => true)
  expect(await deployAction('webhook', work)).toBe(true)
  expect(work).toHaveBeenCalledTimes(1)
})

it('the controller claim has a closed shape, owner and operation identity', async () => {
  const { applyGate } = await import('./deploy-gate')
  const input = { owner: 'rust', generation: '2', action: 'claim', id: 'a'.repeat(16) }
  expect(await applyGate(input)).toBe(false)
  vi.stubEnv('DAEDALUS_DEPLOY_GENERATION', 'rust')
  for (const delta of [
    { action: 'pause' },
    { generation: '0' },
    { id: '?'.repeat(16) },
    { owner: 'legacy' },
    { extra: null },
  ]) {
    expect(await applyGate({ ...input, ...delta })).toBe(false)
  }
  expect(sql).not.toHaveBeenCalled()
  for (const action of ['claim', 'check', 'finish', 'release'])
    expect(await applyGate({ ...input, action })).toBe(true)
  expect(sql.mock.calls.map((c) => c.slice(1))).toEqual(
    ['claim', 'check', 'finish', 'release'].map((action) => [
      'rust',
      '2',
      action,
      'daeda1a500004000aaaaaaaaaaaaaaaa',
    ]),
  )
  vi.stubEnv('DAEDALUS_DEPLOY_GENERATION', '3')
  expect(await applyGate({ ...input, owner: 'legacy' })).toBe(false)
  expect(await applyGate({ ...input, owner: 'legacy', generation: '3' })).toBe(true)
})
