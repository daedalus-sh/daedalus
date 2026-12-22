import { describe, expect, it, vi } from 'vitest'
import { controllerMetric, directMetricSelection, runOnControllerSocket } from './bridge'
import { dispatch } from './dispatch'

const { invoke, state } = vi.hoisted(() => ({
  invoke: vi.fn(async () => 'ok'),
  state: {
    actor: { ok: true, value: 'owner' },
    admin: true,
    role: 'guest' as 'guest' | 'member',
    verdict: 'proxied' as 'proxied' | 'reader',
  },
}))
vi.mock('./authz', () => ({ authorize: async () => state }))
vi.mock('./request-gate', () => ({ verdictOf: () => state.verdict }))
vi.mock('./session', () => ({ originOf: () => 'https://controller.invalid' }))
vi.mock('./legacy.gen', () => ({
  legacy: new Map([
    ['profile.account', { admin: false, call: invoke }],
    ['apps.list', { admin: false, call: invoke }],
    ['tab.read', { admin: false, read: true, call: invoke }],
    ['machine.report', { admin: false, call: invoke }],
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

const MACHINE = { id: '0123456789abcdef', board: false, macos: true, browsers: false, ios: false }

it('keeps the metric handoff request-local and rechecks the owner after composition', async () => {
  const challenge = 'node-cpu-0123456789abcdef0123456789abcdef'
  const load = (selected: string | null, id = 'machine.report', input: unknown = MACHINE) =>
    runOnControllerSocket(() =>
      dispatch(
        new Request('https://controller.invalid/api/controller/' + id, {
          method: 'POST',
          headers: {
            origin: 'https://controller.invalid',
            'content-type': 'application/json',
            'x-controller-revision': 'one',
            'x-controller-required': 'owner',
            ...(selected === null ? {} : { 'x-controller-daily': selected }),
          },
          body: JSON.stringify({ id, version: 1, revision: 'one', requestId: 'r', input }),
        }),
      ),
    )
  invoke.mockClear()
  try {
    // The controller's own operations take no handoff here since 6.10.1.
    const nonce = challenge.slice(-32)
    expect((await load(challenge, 'tab.read', { module: 'network', tab: 'proxy' })).status).toBe(
      403,
    )
    expect((await load(nonce, 'tab.read', { module: 'network', tab: 'proxy' })).status).toBe(403)
    expect((await load('apps-list-' + nonce, 'apps.list', null)).status).toBe(403)
    expect((await load(nonce)).status).toBe(403)
    expect(invoke).not.toHaveBeenCalled()
    invoke.mockImplementation(async () => {
      await Promise.resolve()
      return controllerMetric() ?? 'original'
    })
    const [handed, plain] = await Promise.all([load(challenge), load(null)])
    expect(handed.headers.get('x-controller-daily')).toBe(challenge)
    expect((await handed.json()).value).toBe('node-cpu')
    expect((await plain.json()).value).toBe('original')
    invoke.mockImplementationOnce(async () => {
      state.admin = false
      return 'private'
    })
    expect((await load(challenge)).status).toBe(403)
  } finally {
    state.admin = true
    invoke.mockReset()
  }
})

it('binds the machine CPU scope to the report and its existing boolean flags', () => {
  const challenge = 'node-cpu-' + 'c'.repeat(32)
  const input = MACHINE
  const select = (value: unknown) => directMetricSelection('machine.report', value, challenge)
  expect(select(input)).toBe('node-cpu')
  expect(select({ id: input.id })).toBe('node-cpu')
  for (const patch of [
    { id: '0123456789abcdeF' },
    { board: 'true' },
    { id: '0123456789abcd.*' },
    { watch: true },
  ]) {
    expect(select({ ...input, ...patch })).toBeUndefined()
  }
  expect(directMetricSelection('machines.accessory_system', input, challenge)).toBeUndefined()
})

it('limits log viewer rechecks to a current owner on the private socket', async () => {
  const check = 'e'.repeat(32)
  const request = (value: string) =>
    dispatch(
      new Request('https://controller.invalid/api/controller/bootstrap', {
        headers: { 'x-controller-revision': 'one', 'x-controller-viewer': value },
      }),
    )
  expect((await request(check)).status).toBe(404)
  const was = state.admin
  try {
    state.admin = true
    expect(await (await runOnControllerSocket(() => request(check))).json()).toEqual({
      check,
      owner: 'owner',
    })
    expect((await runOnControllerSocket(() => request('invalid'))).status).toBe(403)
    state.admin = false
    expect((await runOnControllerSocket(() => request(check))).status).toBe(403)
  } finally {
    state.admin = was
  }
})

describe('authorize-only', () => {
  const nonce = 'c'.repeat(32)
  const ask = (
    id: string,
    { revision = 'one', required = 'owner', grant = nonce as string | null, extra = {} } = {},
  ) =>
    runOnControllerSocket(() =>
      dispatch(
        new Request('https://controller.invalid/api/controller/' + id, {
          method: 'POST',
          headers: {
            'x-controller-revision': 'one',
            'x-controller-required': required,
            origin: 'https://controller.invalid',
            'content-type': 'application/json',
            ...(grant === null ? {} : { 'x-controller-authorize-only': grant }),
            ...extra,
          },
          body: JSON.stringify({ id, requestId: 'request', version: 1, revision }),
        }),
      ),
    )
  const read = (id: string, grant = nonce) =>
    runOnControllerSocket(() =>
      dispatch(
        new Request('https://controller.invalid/api/controller/' + id, {
          headers: {
            'x-controller-revision': 'one',
            'x-controller-authorize-only': grant,
            'x-controller-read': Buffer.from(
              JSON.stringify({ id, requestId: 'request', version: 1, revision: 'one' }),
            ).toString('base64'),
          },
        }),
      ),
    )
  const granted = async (response: Response) => {
    expect(response.status).toBe(204)
    expect(response.headers.get('x-controller-authorize-only')).toBe(nonce)
    expect(response.headers.get('cache-control')).toBe('no-store')
    expect(await response.text()).toBe('')
  }

  it('names the signed-in actor with the grant', async () => {
    const response = await ask('apps.list')
    await granted(response)
    expect(response.headers.get('x-controller-actor')).toBe('owner')
  })

  it('grants what the same request would be allowed, and never calls the handler', async () => {
    invoke.mockClear()
    try {
      await granted(await ask('apps.list'))
      await granted(await ask('apply'))
      // The same refusals, in the same order, as a request that would run.
      expect((await ask('apps.list', { revision: 'old' })).status).toBe(412)
      expect((await ask('apps.list', { required: 'signin' })).status).toBe(403)
      expect(
        (await ask('apps.list', { extra: { origin: 'https://outside.invalid' } })).status,
      ).toBe(403)
      expect((await ask('apps.list', { extra: { 'content-type': 'text/plain' } })).status).toBe(415)
      expect((await ask('absent')).status).toBe(404)
      state.admin = false
      for (const role of ['member', 'guest'] as const) {
        state.role = role
        for (const id of ['apps.list', 'apps.variable_reveal', 'apply']) {
          expect((await ask(id)).status).toBe(403)
        }
        const self = await ask('profile.account', { required: 'self' })
        if (role === 'member') await granted(self)
        else expect(self.status).toBe(403)
      }
      state.actor.ok = false
      expect((await ask('apps.list')).status).toBe(401)
      expect(invoke).not.toHaveBeenCalled()
    } finally {
      state.actor.ok = true
      state.admin = true
      state.role = 'guest'
      invoke.mockClear()
    }
  })

  it('refuses a malformed nonce, a daily challenge beside it, and bootstrap', async () => {
    invoke.mockClear()
    for (const grant of ['', 'C'.repeat(32), 'c'.repeat(31), 'g'.repeat(32)]) {
      expect((await ask('apps.list', { grant })).status).toBe(400)
    }
    const daily = await ask('tab.read', { extra: { 'x-controller-daily': 'a'.repeat(32) } })
    expect(daily.status).toBe(400)
    const bootstrap = await runOnControllerSocket(() =>
      dispatch(
        new Request('https://controller.invalid/api/controller/bootstrap', {
          headers: { 'x-controller-revision': 'one', 'x-controller-authorize-only': nonce },
        }),
      ),
    )
    expect(bootstrap.status).toBe(400)
    // Without the header nothing changes: the handler runs and answers.
    const legacy = await ask('apps.list', { grant: null })
    expect(legacy.status).toBe(200)
    expect(legacy.headers.get('x-controller-authorize-only')).toBeNull()
    expect(invoke).toHaveBeenCalledTimes(1)
    invoke.mockClear()
  })

  it('grants the reader channel its reads only', async () => {
    invoke.mockClear()
    state.verdict = 'reader'
    try {
      await granted(await read('tab.read'))
      expect((await read('apps.list')).status).toBe(403)
      expect((await read('tab.read', 'bad')).status).toBe(400)
      expect(invoke).not.toHaveBeenCalled()
    } finally {
      state.verdict = 'proxied'
    }
  })
})
