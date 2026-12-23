import { describe, expect, it } from 'vitest'
import { MODULES } from '../../lib/modules/registry'
import type { RailBadges } from '../../lib/rail-badge'
import { placeDots, problemsOf } from './dots'
import { type At, atOf, openOf } from './open'

const open = (at: At) => openOf(at, MODULES)
const page = (key: string, sub?: string): At => ({ kind: 'page', key, ...(sub ? { sub } : {}) })
const app = (over: object = {}): At => ({
  kind: 'app',
  name: 'demo',
  tab: 'overview',
  icon: true,
  postgres: false,
  vpn: false,
  ...over,
})
const up = (at: At) => open(at).up.map((u) => u.label)

describe('what is open', () => {
  it('names a place on its first page and an item inside it', () => {
    expect(open(page('system/host'))).toMatchObject({ title: 'Server', root: true, up: [] })
    expect(open(page('network/dns')).title).toBe('Network')
    expect(up(page('network/dns'))).toEqual(['Server'])
    expect(open(page('network/dns')).thing?.rows.find((r) => r.on)?.label).toBe('Network')
  })

  it('puts a page under another below it', () => {
    expect(up(page('apps:apps', 'Add an app'))).toEqual(['Apps'])
    expect(up(page('/logs', 'demo'))).toEqual(['Server', 'Logs'])
  })

  it('opens an app as a thing of its own, with what it has', () => {
    const bare = open(app())
    expect(bare).toMatchObject({ title: 'demo', root: true })
    expect(bare.thing?.rows.map((r) => r.id)).not.toContain('database')
    expect(open(app({ postgres: true })).thing?.rows.map((r) => r.id)).toContain('database')
    expect(up(app({ tab: 'logs' }))).toEqual(['Apps', 'demo'])
    expect(up(app({ tab: 'deployments', build: 'Build' }))).toEqual([
      'Apps',
      'demo',
      'What changed',
    ])
  })

  it('opens a device with the pages it has', () => {
    const at: At = { kind: 'device', id: '0', name: 'laptop', os: 'macos', tab: 'machine' }
    expect(open(at)).toMatchObject({ title: 'Machine', root: false })
    expect(up(at)).toEqual(['Devices', 'laptop'])
    expect(open(at).thing?.rows.map((r) => r.label)).not.toContain('Log')
    // The one the app runs on has its log too, at its own address.
    expect(open({ ...at, id: null }).thing?.rows.map((r) => r.label)).toContain('Log')
  })
})

describe('the open page, as the router says it', () => {
  const at = (routeId: string, rest: object = {}) =>
    atOf([
      { routeId: '__root__', params: {}, search: {} },
      { routeId, params: {}, search: {}, ...rest },
    ])

  it('reads each address', () => {
    expect(at('/')).toEqual(page('/'))
    expect(at('/settings')).toEqual(page('settings:general'))
    expect(at('/apps/', { search: { tab: 'builder' } })).toEqual(page('apps:builder'))
    expect(
      at('/devices/$id', { params: { id: '0' }, loaderData: { name: 'pc', os: 'windows' } }),
    ).toEqual({
      kind: 'device',
      id: '0',
      name: 'pc',
      os: 'windows',
      tab: 'overview',
    })
    expect(
      at('/c/$category', { params: { category: 'media' }, loaderData: { tab: 'ryot' } }),
    ).toEqual(page('media/ryot'))
  })

  it('keeps an app’s picture on its build page, which does not say', () => {
    const params = { name: 'plain' }
    at('/apps/$name', { params, loaderData: { app: { hasIcon: false } } })
    expect(at('/apps_/$name/builds/$id', { params, loaderData: { app: {} } })).toMatchObject({
      icon: false,
      tab: 'deployments',
    })
  })
})

describe('what needs a look', () => {
  const badges: RailBadges = {
    media: { tone: 'warn', label: 'slow' },
    network: { tone: 'bad', label: 'down' },
    system: { tone: 'ok', label: 'fine' },
  }
  it('is filed where it is looked at, the failed first', () => {
    expect(problemsOf(badges).map((p) => [p.place.id, p.item.id])).toEqual([
      ['server', 'network'],
      ['apps', 'media'],
    ])
    expect(placeDots(badges)).toEqual({
      server: { tone: 'bad', label: 'down' },
      apps: { tone: 'warn', label: 'slow' },
    })
  })
})
