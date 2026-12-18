import { describe, expect, it, vi } from 'vitest'
import {
  controllerCurrent,
  controllerDaily,
  controllerHistory,
  controllerMetric,
  controllerSummary,
  directMetricSelection,
  metricSelection,
  runOnControllerSocket,
  tabInputSelection,
} from './bridge'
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

it('requires exact no-argument registry operations and distinct challenges', () => {
  const challenge = 'registry-images-' + 'a'.repeat(32)
  expect(directMetricSelection('registry.images_tab', undefined, challenge)).toBe('registry-images')
  expect(directMetricSelection('registry.packages_tab', null, challenge)).toBeUndefined()
  expect(directMetricSelection('registry.images_tab', {}, challenge)).toBeUndefined()
  expect(directMetricSelection('tab.read', null, challenge)).toBeUndefined()
  expect(
    directMetricSelection('registry.packages_tab', null, challenge.replace('images', 'packages')),
  ).toBe('registry-packages')
  // Only inputs, without the metrics: the registry tab's other inputs.
  const inputs = 'inputs-' + 'a'.repeat(32)
  expect(directMetricSelection('registry.images_tab', null, inputs)).toBe('inputs')
  expect(directMetricSelection('registry.images_tab', {}, inputs)).toBeUndefined()
  expect(directMetricSelection('builds.builder_tab', null, inputs)).toBeUndefined()
  expect(tabInputSelection('registry.images.catalog', 'registry', 'images')).toBeDefined()
  expect(tabInputSelection('registry.packages.stats', 'registry', 'images')).toBeUndefined()
})
it('keeps registry lists and single app scopes distinct', () => {
  const nonce = 'b'.repeat(32)
  const list = 'apps-list-' + nonce
  const detail = 'apps-get-' + nonce
  expect(directMetricSelection('apps.list', undefined, list)).toBe('apps-list')
  expect(directMetricSelection('apps.list', {}, list)).toBeUndefined()
  expect(directMetricSelection('apps.list', undefined, detail)).toBeUndefined()
  expect(directMetricSelection('apps.get', { name: 'demo' }, detail)).toBe('apps-get')
  expect(directMetricSelection('apps.get', { name: 'demo' }, list)).toBeUndefined()
  expect(directMetricSelection('apps.get', { name: 'other|demo' }, detail)).toBeUndefined()
  expect(directMetricSelection('apps.get', { name: 'demo', extra: true }, detail)).toBeUndefined()
})
it('binds app metrics to the exact validated tab', () => {
  const input = { tab: 'overview', name: 'demo', accessWindow: '7d' }
  for (const [id, key] of [
    ['settings.integration_status', 'settings-mail'],
    ['builds.builder_tab', 'builder-rejected'],
  ] as const) {
    const nonce = key + '-' + 'a'.repeat(32)
    expect(directMetricSelection(id, null, nonce)).toBe(key)
    expect(directMetricSelection(id, {}, nonce)).toBeUndefined()
    expect(directMetricSelection('registry.images_tab', null, nonce)).toBeUndefined()
  }
  const challenge = 'app-overview-' + 'b'.repeat(32)
  const run = (data: unknown) => directMetricSelection('registry.app_tab', data, challenge)
  expect(run(input)).toBe('app-overview')
  for (const mode of ['volume', 'complete', 'activity', 'access']) {
    const key = challenge.replace('overview', mode)
    const tab = mode === 'access' ? 'access' : mode === 'activity' ? 'deployments' : 'overview'
    expect(directMetricSelection('registry.app_tab', { ...input, tab }, key)).toBe('app-' + mode)
    expect(directMetricSelection('registry.app_tab', { ...input, tab: 'vpn' }, key)).toBeUndefined()
    expect(
      directMetricSelection('registry.app_tab', { ...input, tab, name: 'a|b' }, key),
    ).toBeUndefined()
  }
  const vpn = { ...input, tab: 'vpn' }
  expect(run(vpn)).toBeUndefined()
  expect(directMetricSelection('registry.app_tab', vpn, challenge.replace('overview', 'vpn'))).toBe(
    'app-vpn',
  )
  for (const patch of [
    { name: 'bad|app' },
    { tab: 'database' },
    { accessWindow: '1y' },
    { extra: true },
  ])
    expect(run({ ...input, ...patch })).toBeUndefined()
  expect(
    directMetricSelection(
      'registry.app_tab',
      { ...input, tab: 'database' },
      challenge.replace('overview', 'database'),
    ),
  ).toBe('app-database')
})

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

it('keeps the daily handoff request-local and rechecks the owner after composition', async () => {
  const challenge = '0123456789abcdef0123456789abcdef'
  const load = (tab: string, selected: boolean, prefix = '', module = 'network') =>
    runOnControllerSocket(() =>
      dispatch(
        new Request('https://controller.invalid/api/controller/tab.read', {
          method: 'POST',
          headers: {
            origin: 'https://controller.invalid',
            'content-type': 'application/json',
            'x-controller-revision': 'one',
            'x-controller-required': 'owner',
            ...(selected ? { 'x-controller-daily': prefix + challenge } : {}),
          },
          body: JSON.stringify({
            id: 'tab.read',
            version: 1,
            revision: 'one',
            requestId: 'r',
            input: { module, tab },
          }),
        }),
      ),
    )
  invoke.mockClear()
  try {
    expect((await load('dns', true)).status).toBe(403)
    expect(invoke).not.toHaveBeenCalled()
    invoke.mockImplementation(async () => {
      await Promise.resolve()
      const selected = controllerMetric()
      if (controllerCurrent()) return controllerHistory() ? 'general' : 'current'
      if (controllerHistory()) return 'history'
      if (controllerSummary()) return controllerDaily() ? 'both' : 'summary'
      return controllerDaily() ? 'delegated' : (selected ?? 'original')
    })
    for (const [module, tab, key] of [
      ['communications', 'relay', 'relay-logs'],
      ['monitoring', 'alerts', 'alert-mail'],
    ] as const) {
      expect((await load('matrix', true, key + '-', module)).status).toBe(403)
      expect((await load(tab, true, key + '-', 'network')).status).toBe(403)
      expect((await (await load(tab, true, key + '-', module)).json()).value).toBe(key)
    }
    for (const key of ['proton-complete', 'proton-logs']) {
      expect((await load('matrix', true, key + '-', 'communications')).status).toBe(403)
      expect((await load('proton', true, key + '-', 'network')).status).toBe(403)
      expect((await (await load('proton', true, key + '-', 'communications')).json()).value).toBe(
        key,
      )
    }
    for (const key of ['inbound-complete', 'ddns-logs']) {
      expect((await load('proxy', true, key + '-')).status).toBe(403)
      expect((await load('wireguard', true, key + '-', 'monitoring')).status).toBe(403)
      expect((await (await load('wireguard', true, key + '-')).json()).value).toBe(key)
    }
    expect((await load('proxy', true, 'inbound-')).status).toBe(403)
    expect((await load('wireguard', true, 'general-')).status).toBe(403)
    expect((await (await load('wireguard', true, 'inbound-')).json()).value).toBe('inbound')
    for (const tab of ['outbound', 'intercept']) {
      expect((await load('wireguard', true, tab + '-')).status).toBe(403)
      expect((await (await load(tab, true, tab + '-')).json()).value).toBe(tab)
    }
    for (const tab of ['matrix', 'proton']) {
      expect((await load(tab, true, tab + '-', 'system')).status).toBe(403)
      expect((await load(tab, true, 'host-', 'communications')).status).toBe(403)
      expect((await (await load(tab, true, tab + '-', 'communications')).json()).value).toBe(tab)
    }
    for (const tab of ['cleanup', 'wanted']) {
      const key = 'media-' + tab + '-'
      expect((await load(tab, true, key, 'network')).status).toBe(403)
      expect((await (await load(tab, true, key, 'media')).json()).value).toBe('media-' + tab)
    }
    for (const tab of ['minecraft', 'factorio']) {
      for (const key of [tab + '-logs', tab + '-complete']) {
        expect(
          (await load(tab === 'minecraft' ? 'factorio' : 'minecraft', true, key + '-', 'gaming'))
            .status,
        ).toBe(403)
        expect((await (await load(tab, true, key + '-', 'gaming')).json()).value).toBe(key)
      }
    }
    for (const key of ['loki-stats', 'monitor-complete']) {
      expect((await load('metrics', true, key + '-', 'monitoring')).status).toBe(403)
      expect((await load('logs', true, key + '-', 'system')).status).toBe(403)
      expect((await (await load('logs', true, key + '-', 'monitoring')).json()).value).toBe(key)
    }
    for (const tab of ['metrics', 'probes', 'logs']) {
      expect((await load(tab, true, 'monitor-' + tab + '-', 'system')).status).toBe(403)
      expect((await load(tab, true, 'host-', 'monitoring')).status).toBe(403)
      expect(
        (await (await load(tab, true, 'monitor-' + tab + '-', 'monitoring')).json()).value,
      ).toBe('monitor-' + tab)
    }
    for (const [tab, scope, wrong] of [
      ['photos', 'home', 'media'],
      ['calibre', 'media', 'home'],
      ['minecraft', 'gaming', 'media'],
      ['factorio', 'gaming', 'network'],
      ['downloaders', 'media', 'network'],
      ['gateway', 'ai', 'network'],
      ['jellyfin', 'media', 'home'],
    ] as const) {
      expect((await load(tab, true, tab + '-', wrong)).status).toBe(403)
      expect((await load(tab, true, 'host-', scope)).status).toBe(403)
      expect((await (await load(tab, true, tab + '-', scope)).json()).value).toBe(tab)
    }
    for (const tab of ['build', 'host', 'memory', 'disks']) {
      expect((await load(tab, true, tab + '-', 'database')).status).toBe(403)
      expect((await load(tab, true, 'garage-', 'system')).status).toBe(403)
      expect((await (await load(tab, true, tab + '-', 'system')).json()).value).toBe(tab)
    }
    for (const tab of ['postgres', 'garage']) {
      expect((await load(tab, true, tab + '-')).status).toBe(403)
      expect((await load(tab, true, 'general-', 'database')).status).toBe(403)
      expect((await (await load(tab, true, tab + '-', 'database')).json()).value).toBe(tab)
    }
    const [daily, legacy] = await Promise.all([load('proxy', true), load('proxy', false)])
    expect(daily.headers.get('x-controller-daily')).toBe(challenge)
    expect((await daily.json()).value).toBe('delegated')
    expect((await legacy.json()).value).toBe('original')
    expect((await load('proxy', true, 'history-')).status).toBe(403)
    expect((await load('general', true, 'both-')).status).toBe(403)
    expect((await (await load('general', true, 'history-')).json()).value).toBe('history')
    for (const mode of ['current', 'general']) {
      expect((await load('proxy', true, mode + '-')).status).toBe(403)
      expect((await (await load('general', true, mode + '-')).json()).value).toBe(mode)
    }
    for (const mode of ['both', 'summary']) {
      const response = await load('proxy', true, mode + '-')
      expect((await response.json()).value).toBe(mode)
    }
    expect((await load('proxy', true, 'all-')).status).toBe(403)
    invoke.mockImplementationOnce(async () => {
      state.admin = false
      return 'private'
    })
    expect((await load('proxy', true)).status).toBe(403)
  } finally {
    state.admin = true
    invoke.mockReset()
  }
})

it('binds the machine CPU scope to the report and its existing boolean flags', () => {
  const challenge = 'node-cpu-' + 'c'.repeat(32)
  const input = { id: '0123456789abcdef', board: false, macos: true, browsers: false, ios: false }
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

describe('tab inputs the controller fills', () => {
  it('admits only known ids of the tab asked, once each', () => {
    const ids = 'database.postgres.version'
    expect(tabInputSelection(ids, 'database', 'postgres')).toEqual(new Set([ids]))
    expect(tabInputSelection(ids, 'database', 'garage')).toBeUndefined()
    expect(tabInputSelection(`${ids},${ids}`, 'database', 'postgres')).toBeUndefined()
    expect(tabInputSelection('', 'database', 'postgres')).toBeUndefined()
    expect(tabInputSelection('toString', 'database', 'postgres')).toBeUndefined()
    expect(metricSelection(`inputs-${'a'.repeat(32)}`, 'database', 'postgres')).toBe('inputs')
  })
})
