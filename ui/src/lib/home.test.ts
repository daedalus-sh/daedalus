import { describe, expect, it } from 'vitest'
import type { Concern, Happened, Owner, Verdict } from '../host/controller/generated'
import type { AppListRow } from './apps/replies'
import {
  askedBy,
  concernTo,
  dayOf,
  faceOf,
  happenedTo,
  lineOf,
  ownerTo,
  pageOfModule,
  placeDots,
  told,
  whenOf,
} from './home'
import { FEW, tilesOf } from './home-tiles'
import type { ModuleSwitch } from './module-switch'
import { MODULES } from './modules/registry'

const mod = (id: string): Owner => ({ kind: 'module', id, name: id })
const own = (id: string): Owner => ({ kind: 'app', id, name: id })
const concern = (over: Partial<Concern>): Concern => ({
  kind: 'service',
  name: 'x',
  owner: null,
  status: 'attention',
  says: 'It is slow.',
  since: null,
  ...over,
})
const verdict = (concerns: Concern[]): Verdict => ({
  checkedAt: 0,
  home: { status: 'attention', says: '', since: null, concerns, muted: [], unread: [] },
  services: [],
  computers: [{ id: '7', name: 'desk', status: 'attention', says: '', since: null }],
})

describe('where a thing is looked at', () => {
  it('is its own page, for an app, a service and the server', () => {
    expect(ownerTo(own('demo'), MODULES)).toMatchObject({ to: '/apps/$name' })
    expect(pageOfModule('immich', MODULES)?.key).toBe('service:immich')
    expect(ownerTo({ kind: 'os', id: 'os', name: 'NixOS' }, MODULES)).toMatchObject({
      to: '/computers/home',
    })
    expect(ownerTo(mod('nobody'), MODULES)).toBeNull()
  })

  it('is the disk, the job, the computer or the log when no service has it', () => {
    const to = (c: Partial<Concern>) => concernTo(concern(c), verdict([]), MODULES)
    expect(to({ kind: 'disk', name: 'nvme0n1' }).to).toMatchObject({ search: { tab: 'disks' } })
    expect(to({ kind: 'disk', name: 'tank' }).to).toMatchObject({ search: { tab: 'pools' } })
    expect(to({ kind: 'job' }).to).toMatchObject({ search: { tab: 'jobs' } })
    expect(to({ kind: 'computer', name: 'desk' })).toMatchObject({
      to: { params: { id: '7' } },
      place: 'computers',
    })
    expect(to({ kind: 'unit', name: 'a.service' }).to).toMatchObject({
      to: '/logs',
      search: { find: 'a.service' },
    })
  })
})

describe('the bar’s dots', () => {
  it('mark Home and the place, the worst of each', () => {
    const v = verdict([
      concern({ kind: 'disk', name: 'disk' }),
      concern({ kind: 'job', name: 'job', status: 'down' }),
      concern({ name: 'demo', owner: own('demo') }),
    ])
    expect(placeDots(v, MODULES)).toEqual({
      home: { tone: 'bad', label: 'job: It is slow.' },
      computers: { tone: 'bad', label: 'job: It is slow.' },
      apps: { tone: 'warn', label: 'demo: It is slow.' },
    })
  })
  it('are none when all is well or nothing is known', () => {
    expect(placeDots(verdict([]), MODULES)).toEqual({})
    expect(placeDots(null, MODULES)).toEqual({})
  })
})

const event = (over: Partial<Happened>): Happened => ({
  kind: 'deploy',
  at: 100,
  endedAt: 101,
  server: null,
  says: 'Something.',
  went: 'done',
  why: null,
  who: null,
  about: [{ name: 'demo', owner: own('demo'), from: null, to: 'abc' }],
  id: '1',
  ...over,
})

describe('what happened', () => {
  it('tells a build and its going live as one thing', () => {
    const live = event({})
    const built = event({ kind: 'build' })
    const failed = event({ kind: 'build', went: 'failed' })
    const other = event({ kind: 'build', about: [{ ...built.about[0], to: 'def' } as never] })
    expect(told([live, built, failed, other])).toEqual([live, failed, other])
  })
  it('names what it was about and what of it', () => {
    const about = { name: 'web', owner: mod('ryot'), from: 'v1.0.0', to: 'v1.1.0' }
    expect(lineOf(event({ kind: 'update', about: [about] }), MODULES)).toEqual({
      name: 'Ryot',
      what: 'Updated to 1.1.0',
    })
    expect(lineOf(event({ kind: 'update', about: [about, about, about] }), MODULES)).toEqual({
      name: 'Ryot and 2 more',
      what: 'Updated',
    })
    expect(lineOf(event({ kind: 'settings', about: [] }), MODULES).name).toBe('Settings')
    expect(lineOf(event({ kind: 'restart', about: [] }), MODULES).what).toBe('Started')
    expect(lineOf(event({ kind: 'settings', went: 'failed' }), MODULES).what).toBe('Something.')
  })
  it('wears the mark of the service it names', () => {
    const part = (name: string) => ({ name, owner: mod('tv') })
    expect(faceOf(part('qbittorrent'), MODULES)?.id).toBe('qbittorrent')
    expect(faceOf(part('recyclarr'), MODULES)?.id).toBe('tv')
    expect(faceOf(undefined, MODULES)).toBeNull()
  })
  it('leads to the build, the version or the page', () => {
    expect(happenedTo(event({ kind: 'build' }), MODULES)).toMatchObject({
      params: { name: 'demo', id: '1' },
    })
    expect(happenedTo(event({}), MODULES)).toMatchObject({ search: { tab: 'deployments' } })
    expect(happenedTo(event({ kind: 'computer', id: '7' }), MODULES)).toMatchObject({
      params: { id: '7' },
    })
    expect(happenedTo(event({ kind: 'settings', about: [] }), MODULES)).not.toBeNull()
  })
})

describe('moments', () => {
  const now = new Date(2026, 11, 23, 15).getTime()
  const at = (...d: [number, number, number, number, number]) => new Date(...d).getTime() / 1000
  it('are the time of today and the day of before or after', () => {
    expect(whenOf(at(2026, 11, 23, 9, 5), now)).toBe('09:05')
    expect(whenOf(at(2026, 11, 22, 23, 59), now)).toBe('Yesterday')
    expect(dayOf(at(2026, 8, 2, 1, 0), now)).toBe('2 Sep')
    expect(dayOf(at(2028, 0, 14, 1, 0), now)).toBe('14 Jan 2028')
  })
})

describe('your apps', () => {
  const app = (name: string, over: object = {}) =>
    ({ name, stage: 'live', hostname: `${name}.test`, ...over }) as AppListRow
  const on = (id: string, over: object = {}) =>
    ({ id, running: true, web: [{ hostname: `${id}.test` }], ...over }) as unknown as ModuleSwitch
  const ids = (t: ReturnType<typeof tilesOf>) => t.map((x) => x.owner.id)

  it('starts with one service of each kind and your own, and drops none', () => {
    const apps = ['a', 'b', 'c', 'd', 'e'].map((n) => app(n))
    const services = ['tv', 'ryot', 'immich', 'open-webui', 'grocy'].map((n) => on(n))
    const all = ids(tilesOf(apps, services, null, MODULES))
    expect(all.slice(0, FEW)).toEqual(['tv', 'immich', 'open-webui', 'grocy', 'a', 'b', 'c', 'd'])
    expect([...all].sort()).toEqual(['a', 'b', 'c', 'd', 'e', ...services.map((s) => s.id)].sort())
  })
  it('leaves out what is off or has no address, and opens nothing of an app that is off', () => {
    const t = tilesOf(
      [app('a', { stage: 'off' }), app('hidden', { managedInNix: true })],
      [on('ryot', { running: false }), on('immich', { web: [] })],
      null,
      MODULES,
    )
    expect(t).toEqual([{ owner: own('a'), href: null, down: false }])
  })
  it('has the apps that Daedalus itself opens, found from this page or not', () => {
    const its = [on('immich', { web: [], opens: 'http://immich.localhost' })]
    const hrefs = [tilesOf([], its, null, MODULES), tilesOf([], its, null, MODULES, () => null)]
    expect(hrefs.map((t) => t.map((x) => x.href))).toEqual([['http://immich.localhost'], [null]])
  })
})

describe('who asked', () => {
  it('names the group of tools an assistant used, and nothing more of anybody else', () => {
    expect(askedBy({ kind: 'token', name: 'gateway', through: 'server' })).toBe(
      'Claude, through the server tools',
    )
    expect(askedBy({ kind: 'person', name: 'ana@home.me', through: null })).toBe('ana')
  })
})
