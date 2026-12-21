import { describe, expect, it } from 'vitest'
import { fakeController as fake } from './fake'
import type { NodeSummary } from './generated'
import { controllerSet, nodeIdOf, readNode } from './nodes'
import { ControllerError } from './wire'

// The app's machine reads over the controller, against fakes: the live
// controller is never asked anything here, and no command is ever sent.

const KEY_A = 'ab'.repeat(32)
const KEY_B = 'cd'.repeat(32)

describe('a machine’s id', () => {
  it('is sixteen hex characters of the key’s SHA-256', () => {
    expect(nodeIdOf(KEY_A)).toMatch(/^[0-9a-f]{16}$/)
    expect(nodeIdOf(KEY_A)).not.toBe(nodeIdOf(KEY_B))
  })
})

describe('the controller’s set', () => {
  it('is what the controller holds, decided keys only, and never throws', async () => {
    const node = (id: string, state: NodeSummary['state']) => ({ id, state }) as NodeSummary
    const ctrl = fake({
      'nodes.list': () =>
        Promise.resolve({
          nodes: [node('a', 'approved'), node('b', 'pending'), node('c', 'revoked')],
        }),
    })
    const s = await controllerSet({ controller: ctrl }, 0)
    expect(ctrl.calls).toEqual(['nodes.list'])
    expect(s.error).toBeNull()
    expect(s.sent).toEqual([
      { id: 'a', state: 'approved' },
      { id: 'c', state: 'revoked' },
    ])
    const down = await controllerSet({ controller: fake({}) }, 0)
    expect(down.sent).toEqual([])
    expect(down.error).toMatch(/nodes.list/)
  })
})

describe('reading one machine', () => {
  it('says a machine the controller never heard of is not connected', async () => {
    const r = await readNode(
      {
        controller: fake({
          'nodes.get': () => Promise.reject(new ControllerError('not_found', 'no machine')),
        }),
      },
      '0123456789abcdef',
    )
    expect(r.detail).toBeNull()
    expect(r.error).toMatch(/not connected/)
    const down = await readNode({ controller: fake({}) }, '0123456789abcdef')
    expect(down.error).toMatch(/^the controller: fake: nodes.get/)
  })
})
