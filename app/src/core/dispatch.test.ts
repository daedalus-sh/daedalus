import { describe, expect, it, vi } from 'vitest'
import { runOnControllerSocket } from './bridge'
import { dispatch } from './dispatch'

const { invoke, state } = vi.hoisted(() => ({
  invoke: vi.fn(async () => 'ok'),
  state: { actor: { ok: true }, admin: true, role: 'guest' as 'guest' | 'member' },
}))
vi.mock('./authz', () => ({ authorize: async () => state }))
vi.mock('./request-gate', () => ({ verdictOf: () => 'proxied' }))
vi.mock('./session', () => ({ originOf: () => 'https://controller.invalid' }))
vi.mock('./legacy.gen', () => ({
  legacy: new Map([
    ['profile.account', { admin: false, call: invoke }],
    ['apps.list', { admin: false, call: invoke }],
    ['tab.read', { admin: false, read: true, call: invoke }],
    ['apps.variable_reveal', { admin: true, call: invoke }],
    ['apply', { admin: true, call: invoke }],
  ]),
}))
function call(id: string, revision = 'one', required = 'owner') {
  return dispatch(
    new Request('https://controller.invalid/api/controller/' + id, {
      headers: {
        'x-controller-revision': 'one',
        'x-controller-required': required,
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
      404, 200, 200, 200, 412,
    ])
    expect(invoke).toHaveBeenCalledTimes(3)
    expect(await read.json()).toEqual({ requestId: 'request', version: 1, value: 'ok' })
  })
})

it('checks the current browser session again for each Network Proxy read', async () => {
  const read = () =>
    runOnControllerSocket(() =>
      dispatch(
        new Request('https://controller.invalid/api/controller/tab.read', {
          method: 'POST',
          headers: {
            'x-controller-revision': 'one',
            'x-controller-required': 'owner',
            'content-type': 'application/json',
            origin: 'https://controller.invalid',
            'x-reader-token': 'cannot-upgrade-a-browser',
          },
          body: JSON.stringify({
            id: 'tab.read',
            requestId: 'daily',
            version: 1,
            revision: 'one',
            input: { module: 'network', tab: 'proxy' },
          }),
        }),
      ),
    )
  invoke.mockClear()
  try {
    expect((await read()).status).toBe(200)
    state.actor.ok = false
    expect((await read()).status).toBe(401)
    expect(invoke).toHaveBeenCalledTimes(1)
    expect(invoke).toHaveBeenCalledWith({ data: { module: 'network', tab: 'proxy' } })
  } finally {
    state.actor.ok = true
    invoke.mockClear()
  }
})

it('refuses ungranted reads and writes after a role reduction', async () => {
  const read = (id: string, required = 'owner') =>
    runOnControllerSocket(() => call(id, 'one', required))
  invoke.mockClear()
  try {
    expect((await read('tab.read', 'signin')).status).toBe(403)
    expect((await read('tab.read')).status).toBe(200)
    state.admin = false
    for (const role of ['member', 'guest'] as const) {
      state.role = role
      for (const id of ['tab.read', 'apps.list', 'apps.variable_reveal', 'apply']) {
        expect((await read(id)).status).toBe(403)
      }
      expect((await read('profile.account', 'self')).status).toBe(role === 'member' ? 200 : 403)
    }
    expect(invoke).toHaveBeenCalledTimes(2)
  } finally {
    state.admin = true
    state.role = 'guest'
    invoke.mockClear()
  }
})
