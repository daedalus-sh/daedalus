import { describe, expect, it } from 'vitest'
import { applyEdit, type Facts, view } from './network-edit'
import { body, INVALID, MEMBER, plan, render, UNREADABLE, words } from './network-file'

// The same fixtures as agent/controller-core/src/apply/network.rs: the two
// sides must word and render a network edit identically.
const FILE =
  '{"managedBy":"daedalus","version":1,\n  "allocations": {\n    "a": {\n      "subnet": "10.0.0.0/24"\n    }\n  },\n  "exits": {\n    "gluetun": {\n      "keyExpiry": "2027-04-03",\n      "reminderDates": [\n        "2027-03-04"\n      ],\n      "vault": "downloads"\n    }\n  },\n  "overrides": {}\n}\n'

const gluetun = () => ({
  gluetun: { keyExpiry: '2027-04-03', reminderDates: ['2027-03-04'], vault: 'downloads' },
})
const read = { kind: 'read', text: FILE } as const

describe('network.json in the draft', () => {
  it('reads no file and writes none without the member', () => {
    expect(plan({ kind: 'unreadable' }, undefined)).toBeNull()
    expect(plan(read, null)).toBeNull()
  })

  it('renders the committed file unchanged when laid over itself', () => {
    const b = body(FILE)
    expect(b).not.toBeNull()
    expect(render(b ?? {})).toBe(FILE)
    expect(plan(read, { exits: gluetun(), overrides: {} })).toBeNull()
  })

  it('words and renders moves, proxies and exits as the controller does', () => {
    const exits = {
      ...gluetun(),
      test: { keyExpiry: '2028-01-02', reminderDates: ['2027-12-01'], vault: 'test-vpn' },
    }
    const p = plan(read, {
      exits,
      overrides: {
        runs: { sonarr: { exit: 'test' } },
        apps: { argus: { exit: 'gluetun' } },
        proxies: { fetcher: 'egress' },
      },
    })
    if (p === null || typeof p === 'string') throw new Error('expected a plan')
    expect(p.fields).toEqual([
      'exit test added',
      'argus (all its containers) through gluetun',
      'fetcher through egress',
      'sonarr through test',
    ])
    expect(p.render.startsWith('{"managedBy":"daedalus","version":1,\n  "allocations"')).toBe(true)
    expect(p.render).toContain('"proxies": {\n      "fetcher": "egress"\n    }')
    expect(words(body(p.render) ?? {}, body(FILE) ?? {})).toEqual([
      'exit test removed',
      'argus (all its containers) on their default exit',
      'fetcher without a forward proxy',
      'sonarr on its default exit',
    ])
  })

  it('refuses what does not decode', () => {
    expect(plan(read, { exits: {}, overrides: {}, allocations: {} })).toBe(INVALID)
    expect(plan({ kind: 'read', text: '{}' }, { exits: {}, overrides: {} })).toBe(INVALID)
    expect(plan({ kind: 'unreadable' }, { exits: {}, overrides: {} })).toBe(UNREADABLE)
    const p = plan({ kind: 'missing' }, { exits: gluetun(), overrides: {} })
    expect(p !== null && typeof p !== 'string' && p.fields).toEqual(['exit gluetun added'])
  })
})

const facts: Facts = {
  exits: { gluetun: { tenants: ['sonarr'] }, 'gluetun-argus': { tenants: [] } },
  runs: {
    sonarr: { app: null, exit: 'gluetun', eligible: ['gluetun', 'gluetun-argus'] },
    'app-argus': { app: 'argus', exit: 'gluetun-argus', eligible: ['gluetun-argus'] },
  },
  proxies: { fetcher: { allowed: ['egress'] } },
}

describe('a network edit', () => {
  const base = { exits: { ...gluetun(), 'gluetun-argus': { vault: 'argus-vpn' } }, overrides: {} }

  it('moves a run only to an exit its module allows, and back', () => {
    const moved = applyEdit(base, { kind: 'run', id: 'sonarr', exit: 'gluetun-argus' }, facts)
    expect(moved.overrides).toEqual({ runs: { sonarr: { exit: 'gluetun-argus' } } })
    expect(() => applyEdit(base, { kind: 'run', id: 'sonarr', exit: 'other' }, facts)).toThrow(
      /cannot go out through other/,
    )
    expect(applyEdit(moved, { kind: 'run', id: 'sonarr', exit: null }, facts).overrides).toEqual({})
  })

  it('selects and clears a proxy for a direct client, and refuses a VPN client', () => {
    const chosen = applyEdit(base, { kind: 'proxy', id: 'fetcher', peer: 'egress' }, facts)
    expect(chosen.overrides).toEqual({ proxies: { fetcher: 'egress' } })
    expect(
      applyEdit(chosen, { kind: 'proxy', id: 'fetcher', peer: null }, facts).overrides,
    ).toEqual({})
    expect(() => applyEdit(base, { kind: 'proxy', id: 'sonarr', peer: 'egress' }, facts)).toThrow(
      /takes no forward proxy/,
    )
    expect(() => applyEdit(base, { kind: 'proxy', id: 'fetcher', peer: 'other' }, facts)).toThrow()
  })

  it('adds an exit with its dates, and removes only one nothing runs through', () => {
    const add = {
      kind: 'addExit',
      name: 'gluetun-test',
      vault: 'test-vpn',
      keyExpiry: '2028-02-29',
      reminderDates: ['2028-01-01'],
    } as const
    const added = applyEdit(base, add, facts)
    expect(added.exits['gluetun-test']).toEqual({
      keyExpiry: '2028-02-29',
      reminderDates: ['2028-01-01'],
      vault: 'test-vpn',
    })
    expect(() => applyEdit(added, add, facts)).toThrow(/exists/)
    expect(() => applyEdit(base, { ...add, vault: 'downloads' }, facts)).toThrow(/already uses/)
    expect(() => applyEdit(base, { ...add, keyExpiry: '2027-02-29' }, facts)).toThrow(/date/)
    expect(() => applyEdit(base, { ...add, reminderDates: ['2029-01-01'] }, facts)).toThrow()
    expect(applyEdit(added, { kind: 'removeExit', name: 'gluetun-test' }, facts).exits).toEqual(
      base.exits,
    )
    expect(() => applyEdit(base, { kind: 'removeExit', name: 'gluetun' }, facts)).toThrow(
      /still carries sonarr/,
    )
  })

  it('shows the draft against the file', () => {
    const v = view(read, { exits: gluetun(), overrides: { runs: { sonarr: { exit: 'x' } } } })
    expect(v.changes).toEqual(['sonarr through x'])
    expect(v.blocked).toBeNull()
    expect(view({ kind: 'unreadable' }, { exits: {}, overrides: {} }).blocked).toBe(UNREADABLE)
    expect(view(read, undefined).changes).toEqual([])
    expect(MEMBER).toBe('networkFile')
  })
})
