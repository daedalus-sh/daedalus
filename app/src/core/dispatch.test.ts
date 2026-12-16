import { describe, expect, it, vi } from 'vitest'
import { runOnControllerSocket } from './bridge'
import { dispatch } from './dispatch'

const { invoke, state } = vi.hoisted(() => ({
  invoke: vi.fn(async () => 'ok'),
  state: { actor: { ok: true }, admin: false },
}))
vi.mock('./authz', () => ({ authorize: async () => state }))
vi.mock('./request-gate', () => ({ verdictOf: () => 'proxied' }))
vi.mock('./session', () => ({ originOf: () => 'https://controller.invalid' }))
vi.mock('./legacy.gen', () => ({
  legacy: new Map([
    ['apps.list', { admin: false, call: invoke }],
    ['apps.variable_reveal', { admin: true, call: invoke }],
    ['apply', { admin: true, call: invoke }],
  ]),
}))
function call(id: string, revision = 'one') {
  return dispatch(
    new Request('https://controller.invalid/api/controller/' + id, {
      headers: {
        'x-controller-revision': 'one',
        origin: 'https://controller.invalid',
        'content-type': 'application/json',
      },
      method: 'POST',
      body: JSON.stringify({ id, requestId: 'request', version: 1, revision }),
    }),
  )
}
describe('legacy operation boundary', () => {
  it('keeps socket provenance local to the request and checks privileges on every call', async () => {
    const [tcp, read, sensitive, write, stale] = await Promise.all([
      call('apps.list'),
      runOnControllerSocket(() => call('apps.list')),
      runOnControllerSocket(() => call('apps.variable_reveal')),
      runOnControllerSocket(() => call('apply')),
      runOnControllerSocket(() => call('apps.list', 'old')),
    ])
    expect([tcp.status, read.status, sensitive.status, write.status, stale.status]).toEqual([
      404, 200, 403, 403, 412,
    ])
    expect(invoke).toHaveBeenCalledTimes(1)
    expect(await read.json()).toEqual({ requestId: 'request', version: 1, value: 'ok' })
  })
})
