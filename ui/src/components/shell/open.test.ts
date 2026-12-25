import { describe, expect, it } from 'vitest'
import { MODULES } from '../../lib/modules/registry'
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
    expect(open(page('/computers/home'))).toMatchObject({ title: 'Home computer', root: true })
    expect(open(page('network/dns')).title).toBe('Network')
    expect(up(page('network/dns'))).toEqual(['Computers', 'Home computer'])
    expect(open(page('network/dns')).thing?.rows.find((r) => r.on)?.label).toBe('Network')
  })

  it('lists nothing under Home, whose other pages its parts lead to', () => {
    expect(open(page('/'))).toMatchObject({ title: 'Home', root: true, thing: null })
    expect(open(page('/waiting'))).toMatchObject({ title: 'Waiting for you', thing: null })
    expect(up(page('/problems'))).toEqual(['Home'])
  })

  it('keeps the groups of Apps on one page, its services under theirs', () => {
    for (const key of ['apps:apps', 'apps:yours', 'apps:media'])
      expect(open(page(key))).toMatchObject({ title: 'Apps', root: true, thing: null, up: [] })
    expect(up(page('/catalog'))).toEqual(['Apps'])
    expect(up({ kind: 'service', id: 'jellyfin', tab: 'logs' })).toEqual([
      'Apps',
      'Media',
      'Jellyfin',
    ])
  })

  it('puts a page under another below it', () => {
    expect(up(page('apps:apps', 'Add an app'))).toEqual(['Apps'])
    expect(up(page('/logs', 'demo'))).toEqual(['Computers', 'Home computer', 'Logs'])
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
    expect(open(at)).toMatchObject({ title: 'Details', root: false })
    expect(up(at)).toEqual(['Computers', 'laptop'])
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
    expect(at('/computers/home/$page', { params: { page: 'builds' } })).toEqual(
      page('/computers/home/builds'),
    )
    expect(
      at('/computers/$id', { params: { id: '0' }, loaderData: { name: 'pc', os: 'windows' } }),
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
