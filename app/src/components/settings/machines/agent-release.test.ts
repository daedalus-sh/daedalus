import { describe, expect, it } from 'vitest'
import type { Machine } from '../../../lib/dashboard/machines'
import type { NodeRow } from '../../../lib/repo/nodes'
import { appliedLine, applyAllOf, newer, versionOf } from './agent-release'

const machine = (
  id: string,
  over: { running: string; ready?: string | null; pin?: string; light?: boolean; state?: string },
): Machine =>
  ({
    node: {
      id,
      name: id,
      light: over.light ?? false,
      state: over.state ?? 'approved',
      agentVersion: over.running,
      policy: over.pin === undefined ? {} : { agentPin: over.pin },
    } as unknown as NodeRow,
    pending: null,
    status: { version: over.running, update_ready: over.ready ?? null },
    shape: null,
  }) as unknown as Machine

describe('the agent release row', () => {
  it('reads versions with build metadata dropped, and compares them as numbers', () => {
    expect(versionOf('0.40.0+g1a2b')).toEqual([0, 40, 0])
    expect(versionOf('nonsense')).toBeNull()
    expect(newer('0.40.10', '0.40.9')).toBe(true)
    expect(newer('0.40.0', '0.40.0')).toBe(false)
    expect(newer('0.39.4', '0.40.0')).toBe(false)
  })

  it('says what the box applies', () => {
    expect(appliedLine(null, '0.40.0', null)).toMatch(/nothing applied/)
    expect(appliedLine(null, '0.40.0', '0.41.0')).toMatch(/0.41.0 is kept, ready; the box has not/)
    expect(appliedLine('0.40.0', '0.40.0', '0.41.0')).toMatch(/held at 0.40.0.*0.41.0 is kept/)
    expect(appliedLine('0.41.0', '0.40.0', '0.41.0')).toMatch(/0.41.0 applied/)
  })
})

describe('apply to every machine', () => {
  it('offers the newest kept release to every approved machine that reads it and runs older', () => {
    const offer = applyAllOf([
      machine('mac', { running: '0.40.0', ready: '0.41.0' }),
      machine('pc', { running: '0.40.1', ready: '0.40.2' }),
      machine('done', { running: '0.40.0', ready: '0.41.0', pin: '0.41.0' }),
      machine('new', { running: '0.41.0' }),
      machine('old', { running: '0.38.0' }),
      machine('phone', { running: '0.40.0', light: true }),
      machine('gone', { running: '0.40.0', state: 'revoked' }),
    ])
    expect(offer?.version).toBe('0.41.0')
    expect(offer?.targets.map((t) => t.id)).toEqual(['mac', 'pc'])
  })

  it('offers nothing when no agent keeps a newer release or every machine has it', () => {
    expect(applyAllOf([machine('mac', { running: '0.40.0' })])).toBeNull()
    expect(applyAllOf([machine('mac', { running: '0.41.0', ready: '0.41.0' })])).toBeNull()
  })
})
