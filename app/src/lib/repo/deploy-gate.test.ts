import { afterEach, expect, it, vi } from 'vitest'

const sql = vi.hoisted(() => vi.fn())
vi.mock('../../host/db', () => ({ sql }))
afterEach(() => {
  vi.unstubAllEnvs()
  vi.restoreAllMocks()
  sql.mockReset()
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
