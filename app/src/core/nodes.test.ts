import { describe, expect, it, vi } from 'vitest'
import type { Ctx } from './ctx'

// What the app still does around a machine (wave 6.3.6: the decisions, the
// rows and everything that follows them are the controller's): a command,
// which a phone or tablet never takes.

const h = vi.hoisted(() => ({
  rows: [] as Record<string, unknown>[],
  commands: [] as unknown[],
}))

vi.mock('../host/machines-rows', () => ({
  controllerRows: async () =>
    h.rows.map((r) => ({ firstSeenAt: new Date(0), policy: {}, device: null, mac: null, ...r })),
}))

const flows = await import('./nodes')

describe('a phone or tablet', () => {
  const controller = {
    call: async (m: string, p: unknown) => {
      h.commands.push([m, p])
      return { delivered: true, queued: false }
    },
  }
  const withController = { controller } as unknown as Ctx

  it('takes no command, and a machine does', async () => {
    h.rows = [
      { id: 'n1', os: 'ios' },
      { id: 'n2', os: 'macos' },
    ]
    expect(await flows.sendNodeCommand(withController, 'n1', 'check_update')).toEqual({
      ok: false,
      reason: 'An iPhone takes no commands from the box.',
    })
    expect(h.commands).toEqual([])
    expect((await flows.sendNodeCommand(withController, 'n2', 'check_update')).ok).toBe(true)
    expect(h.commands).toEqual([['nodes.command', { id: 'n2', command: 'check_update' }]])
    expect(await flows.sendNodeCommand(withController, 'n3', 'check_update')).toEqual({
      ok: false,
      reason: 'No such machine.',
    })
  })
})
