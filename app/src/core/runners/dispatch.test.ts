import { expect, it, vi } from 'vitest'
import type { Ctx } from '../ctx'
import { pass } from './dispatch'

const api = vi.hoisted(() => ({
  registerRunner: vi.fn(async () => ({ ok: true, value: { githubId: 3, jitconfig: 'fixture' } })),
  runnersConfigured: () => true,
  removeRunner: vi.fn(async () => ({ ok: true })),
}))
const db = vi.hoisted(() => ({
  queuedJobs: vi.fn(async () => [
    { id: 1, runId: 2, repo: 'org/project', labels: ['self-hosted'], trusted: true },
  ]),
  liveRunners: vi.fn(),
  insertRunner: vi.fn(),
  markEnded: vi.fn(),
  markUp: vi.fn(),
}))
vi.mock('../../lib/repo/runners', () => db)
vi.mock('../../host/runners/github', () => api)
vi.mock('../../lib/repo/nodes', () => ({
  allNodeRows: async () => [
    { state: 'approved', policy: { runners: true }, id: 'a', os: 'macos', arch: 'aarch64' },
  ],
}))
vi.mock('../../lib/nodes-file', () => ({ netNameOf: () => 'mac' }))

it('keeps a lost start across passes, then recovers without a second credential', async () => {
  const now = Date.now()
  const createdAt = new Date(now - 240000)
  const slot = {
    releaseAt: now + 60000,
    held: new Map(),
    notes: [],
    again: false,
    running: null,
    at: null,
    handle: null,
  }
  const report = {
    connected: true,
    received_at: createdAt.toISOString(),
    runners: {
      enabled: true,
      blocked: null,
      slots: 2,
      runs: [] as { name: string; phase: string }[],
    },
  }
  const call = vi.fn(async (op: string) => {
    if (op === 'nodes.runners') return report
    throw new Error('fixture')
  })
  const ctx = { controller: { call } } as unknown as Ctx
  db.liveRunners.mockResolvedValue([])
  await pass(ctx, slot)
  expect(db.insertRunner).toHaveBeenCalledOnce()
  expect(db.markEnded).not.toHaveBeenCalled()
  expect(api.removeRunner).not.toHaveBeenCalled()
  expect(JSON.stringify(slot.notes)).not.toContain('fixture')
  const row = { ...db.insertRunner.mock.calls[0]?.[0], createdAt, jobId: null, state: 'starting' }
  db.liveRunners.mockResolvedValue([row])
  await pass(ctx, slot)
  expect(db.markEnded).not.toHaveBeenCalled()
  report.connected = false
  await pass(ctx, slot)
  report.connected = true
  report.received_at = new Date(now - 1000).toISOString()
  report.runners.runs.push({ name: row.name, phase: 'running' })
  await pass(ctx, slot)
  expect(db.markUp).toHaveBeenCalledWith(row.name)
  expect(api.registerRunner).toHaveBeenCalledOnce()
  expect(api.removeRunner).not.toHaveBeenCalled()
  report.runners.runs = []
  api.removeRunner.mockResolvedValueOnce({ ok: false })
  await pass(ctx, slot)
  expect(db.markEnded).not.toHaveBeenCalled()
  expect(api.registerRunner).toHaveBeenCalledOnce()
  db.queuedJobs.mockResolvedValue([])
  await pass(ctx, slot)
  expect(db.markEnded).toHaveBeenCalledOnce()
  expect(api.removeRunner).toHaveBeenCalledTimes(2)
})
