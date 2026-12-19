import { mkdtemp, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { Ctx } from '../core/ctx'

// The controller as the Apply's planner (`fleet.daedalus.applyOwner = "rust"`,
// wave 6.5.4): the doors ask `apply.preview` and `apply.run` and keep their own
// shapes, and nothing of this app's own Apply runs (no currentChanges, no
// root.run of `apply`). Under `node` nothing asks the controller's `apply.*`.
// The inputs the controller reads back are host/apply-inputs.ts's.

const h = vi.hoisted(() => ({
  owner: 'rust' as 'node' | 'rust',
  writer: 'legacy' as 'legacy' | 'core',
  synced: [] as string[],
}))

vi.mock('./contract/domains/apply', () => ({
  applyByController: async () => h.owner === 'rust',
  applyExport: async () => ({ owner: h.owner, modulesWriter: 'legacy' }),
  moduleKeysInSite: async () => true,
}))
vi.mock('./contract/domains/nodes', () => ({
  nodesExport: async () => ({ writer: h.writer, built: { sha256: null, nodes: [] } }),
}))
vi.mock('../lib/repo/apps', () => ({
  listApps: async () => {
    throw new Error('the app planned an Apply')
  },
}))
vi.mock('./nodes-file-sync', () => ({
  syncNodesFile: async (_ctx: unknown, actor: string) => {
    h.synced.push(actor)
  },
}))

let dir: string
const previous: Record<string, string | undefined> = {}
let calls: { m: string; p: unknown }[]
let answers: Record<string, unknown>

const ctx = {
  controller: {
    call: async (m: string, p: unknown) => {
      calls.push({ m, p })
      if (m in answers) return answers[m]
      throw new Error(`unexpected ${m}`)
    },
  },
} as unknown as Pick<Ctx, 'controller'>

const change = { name: 'site', fields: ['timezone'] }

beforeEach(async () => {
  dir = await mkdtemp(join(tmpdir(), 'apply-owner-'))
  previous.VERBS_DIR = process.env.VERBS_DIR
  process.env.VERBS_DIR = dir
  calls = []
  h.owner = 'rust'
  h.writer = 'legacy'
  answers = {
    'apply.preview': { changed: [change], site: ['timezone'], blocked: null },
    'apply.run': {
      outcome: 'started',
      id: 'a'.repeat(16),
      operation: 'b'.repeat(16),
      changed: [change],
      reason: '',
    },
  }
})

afterEach(async () => {
  vi.unstubAllEnvs()
  if (previous.VERBS_DIR === undefined) delete process.env.VERBS_DIR
  else process.env.VERBS_DIR = previous.VERBS_DIR
  await rm(dir, { recursive: true, force: true })
})

describe('the controller as the planner', () => {
  it('forwards the authorized discard once and never retries in the legacy writer', async () => {
    vi.stubEnv('DAEDALUS_DEPLOY_GENERATION', 'rust')
    const { discardChanges } = await import('./apply-flow')
    const current = ctx as Pick<Ctx, 'controller' | 'store'>
    const value = { discarded: ['the site'], kept: ['the machines'] }
    answers['apply.discard'] = { ...value, reason: null }
    expect(await discardChanges(current, 'operator')).toEqual({ ok: true, value })
    answers['apply.discard'] = { discarded: [], kept: [], reason: 'busy' }
    expect(await discardChanges(current, 'operator')).toEqual({ ok: false, reason: 'busy' })
    delete answers['apply.discard']
    await expect(discardChanges(current, 'operator')).rejects.toThrow('unexpected apply.discard')
    expect(calls).toEqual(Array(3).fill({ m: 'apply.discard', p: { actor: 'operator' } }))
  })

  it('checks pending registry changes in the controller before secret rotation', async () => {
    vi.stubEnv('DAEDALUS_DEPLOY_GENERATION', 'rust')
    const { secretApplyBlocker } = await import('./apply-flow')
    expect(await secretApplyBlocker(ctx)).toContain('Apply or undo')
    answers['apply.preview'] = { changed: [], site: [], blocked: 'paused' }
    expect(await secretApplyBlocker(ctx)).toBe('paused')
    answers['apply.preview'] = { changed: [], site: [], blocked: null }
    expect(await secretApplyBlocker(ctx)).toBeNull()
    expect(calls.map(({ m }) => m)).toEqual(['apply.preview', 'apply.preview', 'apply.preview'])
  })

  it('the preview is the controller’s, in the MCP shape', async () => {
    const { applyPreview } = await import('./apply-flow')
    expect(await applyPreview(ctx)).toEqual({
      changed: [change],
      site: ['timezone'],
      blocked: null,
    })
    expect(calls.map((c) => c.m)).toEqual(['apply.preview'])
  })

  it('the bar shows the controller’s changes beside the status file', async () => {
    const { pendingApply } = await import('./pending-apply')
    const bar = await pendingApply(ctx)
    expect(bar.changed).toEqual([change])
    expect(bar.status.state).toBe('idle')
  })

  it('an Apply is started by the controller and answered in the flow’s shape', async () => {
    const { runApply } = await import('./apply-flow')
    expect(await runApply(ctx, 'operator')).toEqual({
      ok: true,
      id: 'a'.repeat(16),
      changed: [change],
    })
    expect(calls).toEqual([{ m: 'apply.run', p: { actor: 'operator' } }])
  })

  it('Rust registry uses controller Apply without calling a legacy writer', async () => {
    vi.stubEnv('DAEDALUS_DEPLOY_GENERATION', 'rust')
    const { runApply } = await import('./apply-flow')
    expect((await runApply(ctx, 'operator')).ok).toBe(true)
    h.owner = 'node'
    expect((await runApply(ctx, 'operator')).ok).toBe(false)
    expect(calls).toEqual([{ m: 'apply.run', p: { actor: 'operator' } }])
  })

  it('a refusal keeps its code and sentence', async () => {
    const { runApply } = await import('./apply-flow')
    for (const outcome of ['noop', 'busy', 'unavailable'] as const) {
      answers['apply.run'] = { outcome, id: null, operation: null, changed: [], reason: 'why' }
      expect(await runApply(ctx, 'operator')).toEqual({ ok: false, code: outcome, reason: 'why' })
    }
  })

  it('a running Apply is refused before the controller is asked', async () => {
    await writeFile(
      join(dir, 'apply-status.json'),
      JSON.stringify({ id: 'r1', state: 'running', phase: 'building' }),
    )
    answers['root.follow'] = { run: { outcome: null, detail: '' } }
    const { runApply } = await import('./apply-flow')
    expect(await runApply(ctx, 'operator')).toEqual({
      ok: false,
      code: 'busy',
      reason: 'an apply is already running (building)',
    })
    expect(calls.map((c) => c.m)).not.toContain('apply.run')
  })

  it('with the controller writing nodes.json, the table goes first', async () => {
    h.writer = 'core'
    h.synced = []
    const { runApply } = await import('./apply-flow')
    await runApply(ctx, 'operator')
    expect(h.synced).toEqual(['operator'])
  })
})
