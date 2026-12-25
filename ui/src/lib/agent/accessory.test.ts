import { readdirSync, readFileSync } from 'node:fs'
import { join, relative } from 'node:path'
import { describe, expect, it } from 'vitest'
import type { NodePolicy } from '../../host/node-policy'
import {
  accessoryIdOf,
  accessoryOf,
  isAccessoryId,
  parseMachineId,
  phoneIdOf,
  watchNameOf,
  watchOf,
  watchSays,
  watchSilent,
} from './accessory'
import type { DeviceAccessory } from './light'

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

describe('what a list says of a watch', () => {
  const at = '2026-12-08T16:00:00Z'
  const full = { percent: 45, charging: false }
  it('is its battery while the reading is fresh, and its age after a day', () => {
    const w = watch({ at, battery: full as DeviceAccessory['battery'] })
    expect(watchSays(w, Date.parse('2026-12-08T20:00:00Z'))).toBe('45%')
    expect(watchSilent(w, Date.parse('2026-12-08T20:00:00Z'))).toBe(false)
    expect(watchSays(w, Date.parse('2026-12-24T16:00:00Z'))).toBe('last heard 16 days ago')
    expect(watchSilent(w, Date.parse('2026-12-24T16:00:00Z'))).toBe(true)
  })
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

  it('is the pages that draw one', () => {
    expect(importers).toEqual([
      // The computers, the bar and Search.
      'components/device/all.tsx',
      'components/device/light.tsx',
      'components/device/manage/index.tsx',
      'components/shell/open.ts',
      'components/shell/search-items.ts',
      'routes/computers.$id.tsx',
    ])
  })
})
