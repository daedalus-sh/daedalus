import { expect, it } from 'vitest'
import { captureStatus, selectStatus, withStatusInputs } from './status-inputs'

it('binds each selection to its exact operation and input', () => {
  const rail = 'rail-' + 'a'.repeat(32)
  const dots = 'dots-' + 'b'.repeat(32)
  const id = 'tab_status.tab_status'
  const input = { module: 'network' }
  expect(selectStatus(id, input, dots)).toBe('dots-')
  expect(selectStatus('shell.rail_badges', undefined, rail)).toBe('rail-')
  expect(selectStatus('shell.rail_badges', null, rail)).toBe('rail-')
  expect(selectStatus(id, input, rail)).toBeNull()
  expect(selectStatus(id, { ...input, tab: 'x' }, dots)).toBeNull()
  expect(selectStatus('shell.rail_badges', {}, rail)).toBeNull()
  expect(selectStatus('tab.read', input, dots)).toBeNull()
  expect(selectStatus(id, input, dots + '0')).toBeNull()
})
it('keeps concurrent manifests separate and refuses missing inputs', async () => {
  const run = (id: string) =>
    withStatusInputs('dots-', async () => {
      await Promise.resolve()
      expect(captureStatus([{ id, tabs: [] }])).toBe(true)
      return {}
    })
  const [a, b] = await Promise.all([run('a'), run('b')])
  expect(a.modules).toEqual([{ id: 'a', tabs: [] }])
  expect(b.modules).toEqual([{ id: 'b', tabs: [] }])
  expect(captureStatus([])).toBe(false)
  await expect(withStatusInputs('rail-', async () => ({}))).rejects.toThrow()
})
