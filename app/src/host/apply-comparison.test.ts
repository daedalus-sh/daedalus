import { afterEach, expect, it, vi } from 'vitest'
import type { Ctx } from '../core/ctx'
import { type Candidate, compareApply } from './apply-comparison'

function fixture() {
  return {
    site: { committed: {}, desired: {}, changes: [] },
    records: [
      { name: 'fixture', privateColumn: 'private-sentinel', notes: {}, envVars: [], tasks: [] },
    ],
    manifest: new Map(),
    secretsMoved: new Set(),
    machines: { rows: [], nodes: 'missing' },
    network: { file: { kind: 'missing' }, edit: null },
    changed: [],
  } as unknown as Parameters<typeof compareApply>[2]
}

function context(call: ReturnType<typeof vi.fn>) {
  return { controller: { call } } as unknown as Pick<Ctx, 'controller'>
}

afterEach(() => {
  vi.restoreAllMocks()
})

it('never sends a vault file or an oversized frame and never logs rejected inputs', () => {
  const log = vi.spyOn(console, 'info').mockImplementation(() => {})
  const call = vi.fn()
  const ctx = context(call)
  const candidate = { files: { 'vault/example.sops': 'private-sentinel' }, summary: 'test' }
  compareApply(ctx, 'apply', fixture(), null, null, candidate as unknown as Candidate)
  compareApply(ctx, 'apply', fixture(), null, 'private-sentinel'.repeat(40_000))
  expect(call).not.toHaveBeenCalled()
  expect(log.mock.calls).toEqual([
    ['apply.compare apply invalid'],
    ['apply.compare apply oversized'],
  ])
})

it('lets Apply proceed during a stalled preview and redacts transport failures', async () => {
  const log = vi.spyOn(console, 'info').mockImplementation(() => {})
  let finish: (reply: string) => void = () => {}
  const stalled = new Promise<string>((resolve) => {
    finish = resolve
  })
  const call = vi
    .fn()
    .mockReturnValueOnce(stalled)
    .mockRejectedValueOnce(new Error('private-sentinel'))
  const ctx = context(call)
  compareApply(ctx, 'bar', fixture(), null, null)
  compareApply(ctx, 'bar', fixture(), null, null)
  compareApply(ctx, 'apply', fixture(), null, null)
  expect(call).toHaveBeenCalledTimes(2)
  expect(call.mock.calls[0]?.[0]).toBe('apply.compare')
  expect(call.mock.calls[0]?.[1].snapshot).not.toContain('private-sentinel')
  finish('match')
  await stalled
  expect(log.mock.calls).toContainEqual(['apply.compare apply unavailable'])
  expect(log.mock.calls).toContainEqual(['apply.compare bar occupied'])
  expect(log.mock.calls).toContainEqual(['apply.compare bar match'])
  expect(JSON.stringify(log.mock.calls)).not.toContain('private-sentinel')
})
