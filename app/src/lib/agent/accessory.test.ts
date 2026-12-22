import { readdirSync, readFileSync } from 'node:fs'
import { join, relative } from 'node:path'
import { describe, expect, it } from 'vitest'
import type { NodePolicy } from '../../host/node-policy'
import {
  accessoryIdOf,
  accessoryNamePatch,
  accessoryOf,
  isAccessoryId,
  parseMachineId,
  phoneIdOf,
  watchNameOf,
  watchOf,
} from './accessory'
import type { DeviceAccessory } from './light'
import { nodePolicyPatch } from './policy-patch'

// A phone's watch as a machine: its id, its name, and when there is one. And
// the other half of the promise — that it is a machine only where one is
// drawn: nothing that acts on machines can come by it.

const PHONE = '0123456789abcdef'

const watch = (over: Partial<DeviceAccessory> = {}): DeviceAccessory => ({
  kind: 'watch',
  name: 'Santiago’s Apple Watch',
  model: 'Watch7,5',
  osVersion: '26.1',
  osBuild: '23S37',
  battery: { percent: 64, charging: false },
  storage: null,
  at: '2026-11-12T09:58:30Z',
  ...over,
})

const phone = (over: Record<string, unknown> = {}) => ({
  id: PHONE,
  name: 'Santi’s iPhone',
  state: 'approved' as const,
  light: true,
  policy: {} as NodePolicy,
  device: { accessories: [watch()] },
  ...over,
})

describe('a machine id', () => {
  it('is the box, a node, or a phone’s watch', () => {
    expect(parseMachineId('box')).toEqual({ kind: 'box' })
    expect(parseMachineId(PHONE)).toEqual({ kind: 'node', id: PHONE })
    expect(parseMachineId(`${PHONE}.watch`)).toEqual({
      kind: 'accessory',
      id: `${PHONE}.watch`,
      phone: PHONE,
    })
  })

  it('is nothing else', () => {
    for (const v of [
      '',
      'watch',
      '.watch',
      `${PHONE}.Watch`,
      `${PHONE}.watch.watch`,
      `${PHONE}.watch2`,
      `${PHONE}.phone`,
      `${PHONE.toUpperCase()}.watch`,
      `${PHONE.slice(1)}.watch`,
      'box.watch',
      ` ${PHONE}.watch`,
      `${PHONE}.watch\n`,
      null,
      undefined,
      7,
    ]) {
      expect(parseMachineId(v), String(v)).toBeNull()
      expect(isAccessoryId(v), String(v)).toBe(false)
    }
  })

  it('round-trips a phone’s id', () => {
    expect(accessoryIdOf(PHONE)).toBe(`${PHONE}.watch`)
    expect(phoneIdOf(accessoryIdOf(PHONE))).toBe(PHONE)
    expect(phoneIdOf(PHONE)).toBeNull()
    expect(isAccessoryId(`${PHONE}.watch`)).toBe(true)
  })
})

describe('the watch of a phone', () => {
  it('is the first one its sample listed', () => {
    const second = watch({ name: 'Old watch' })
    expect(watchOf({ accessories: [watch(), second] })?.name).toBe('Santiago’s Apple Watch')
    expect(watchOf({ accessories: [] })).toBeNull()
    expect(watchOf(null)).toBeNull()
  })

  it('exists while its phone is approved and reports one, under the phone’s id', () => {
    expect(accessoryOf(phone())).toEqual({
      id: `${PHONE}.watch`,
      name: 'Santiago’s Apple Watch',
      given: null,
      facts: watch(),
      phone: { id: PHONE, name: 'Santi’s iPhone' },
    })
  })

  it('goes with a revoked phone, a phone without one, and never hangs off a computer', () => {
    expect(accessoryOf(phone({ state: 'revoked' }))).toBeNull()
    expect(accessoryOf(phone({ device: { accessories: [] } }))).toBeNull()
    expect(accessoryOf(phone({ device: null }))).toBeNull()
    expect(accessoryOf(phone({ light: false }))).toBeNull()
  })

  it('takes a fresher reading of the same watch, and never one the row does not hold', () => {
    const fresh = watch({ battery: { percent: 12, charging: true } })
    expect(accessoryOf(phone(), fresh)?.facts.battery?.percent).toBe(12)
    expect(accessoryOf(phone({ device: { accessories: [] } }), fresh)).toBeNull()
  })
})

describe('a watch’s display name', () => {
  it('is the one set here, else the reported one, else what it is', () => {
    expect(watchNameOf({ watchName: 'Wrist' }, watch())).toBe('Wrist')
    expect(watchNameOf({}, watch())).toBe('Santiago’s Apple Watch')
    expect(watchNameOf({ watchName: '  ' }, watch())).toBe('Santiago’s Apple Watch')
    expect(watchNameOf(null, watch({ name: null }))).toBe('Apple Watch')
    expect(watchNameOf({}, watch({ name: '  ' }))).toBe('Apple Watch')
    const named = accessoryOf(phone({ policy: { watchName: 'Wrist' } }))
    expect([named?.name, named?.given]).toEqual(['Wrist', 'Wrist'])
  })

  it('is edited by the watch’s id: one bounded line, empty to clear', () => {
    const id = `${PHONE}.watch`
    expect(accessoryNamePatch({ id, name: '  My   watch ' })).toEqual({
      id,
      phone: PHONE,
      name: 'My watch',
    })
    expect(accessoryNamePatch({ id, name: '' }).name).toBe('')
    expect(() => accessoryNamePatch({ id: PHONE, name: 'x' })).toThrow('watch’s id')
    expect(() => accessoryNamePatch({ id: 'box', name: 'x' })).toThrow('watch’s id')
    expect(() => accessoryNamePatch({ id, name: 7 })).toThrow('text')
    expect(() => accessoryNamePatch({ id, name: 'x'.repeat(41) })).toThrow('longer')
    expect(() => accessoryNamePatch({ id, name: 'a\u0007b' })).toThrow('control')
    expect(() => accessoryNamePatch(null)).toThrow('watch’s id')
  })

  it('is no key of a machine’s policy patch', () => {
    expect(() => nodePolicyPatch({ id: PHONE, set: { watchName: 'Wrist' } })).toThrow(
      'watchName is not a policy key',
    )
    expect(() => nodePolicyPatch({ id: PHONE, unset: ['watchName'] })).toThrow('not a policy key')
  })
})

describe('who can come by a watch', () => {
  // The watch is derived from its phone's row by this one module, so the files
  // that import it are every place a watch can appear on a page. The
  // controller's desired set (agent/src/controller/roster/desired.rs) drops
  // the watch.
  const SRC = join(import.meta.dirname, '..', '..')
  const walk = (dir: string, out: string[] = []): string[] => {
    for (const e of readdirSync(dir, { withFileTypes: true })) {
      const p = join(dir, e.name)
      if (e.isDirectory()) walk(p, out)
      else if (/\.tsx?$/.test(e.name) && !/\.test\.tsx?$/.test(e.name)) out.push(p)
    }
    return out
  }
  const importers = walk(SRC)
    .filter((f) => /from '(?:\.\/|[^']*\/agent\/)accessory'/.test(readFileSync(f, 'utf8')))
    .map((f) => relative(SRC, f))
    .sort()

  it('is the pages that draw one, and the name’s one writer', () => {
    expect(importers).toEqual([
      // The Machines table and the System picker and page.
      'components/machine-picker.tsx',
      'components/settings/machines/index.tsx',
      'components/settings/machines/light.tsx',
      'components/settings/machines/watch.tsx',
      // An id's decoder.
      'lib/contract/fields.ts',
      // The watch's own page.
      'modules/system/view/node/device.tsx',
      'routes/c.$category.tsx',
      'server/nodes.ts',
    ])
  })
})
