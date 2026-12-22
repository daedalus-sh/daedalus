import { describe, expect, it } from 'vitest'
import type { Accessory, NodeDetail } from '../../host/controller/generated'
import { accessoriesOf, type DeviceFacts, deviceFactsFrom } from './light'

// A phone's facts and its watch's, from the document the controller answers to
// what the page draws.

const AT = '2026-11-12T10:00:00.000Z'

const SAID: Accessory = {
  kind: 'watch',
  name: 'Apple Watch',
  model: 'Watch7,5',
  os_name: 'watchOS',
  os_version: 'watchOS 26.1',
  os_build: '23S37',
  battery: {
    percent: 64,
    charging: false,
    health_pct: null,
    cycles: null,
    condition: null,
    low_power: null,
  },
  storage_total_bytes: 64_000_000_000,
  storage_free_bytes: 41_000_000_000,
  sampled_at: '2026-09-27T10:00:05Z',
}
const WATCH = {
  kind: 'watch',
  name: 'Apple Watch',
  model: 'Watch7,5',
  osVersion: '26.1',
  osBuild: '23S37',
  battery: { percent: 64, charging: false },
  storage: { totalBytes: 64_000_000_000, freeBytes: 41_000_000_000 },
  at: '2026-09-27T10:00:05Z',
}

const phone = (accessories: Accessory[] | null) =>
  ({
    status: { os_version: '26.1', version: '1.0.0', memory_bytes: 8 },
    model: 'iPhone17,1',
    agent_version: '1.0.0',
    telemetry:
      accessories === null
        ? null
        : { machine: { model: null }, memory: {}, disks: [], battery: null, accessories },
  }) as unknown as NodeDetail

describe('a phone’s watch', () => {
  it('is read from the phone’s sample, with the time the watch read it', () => {
    expect(deviceFactsFrom(phone([SAID]), null, AT)?.accessories).toEqual([WATCH])
  })

  it('takes the phone’s reading time when the watch gave none that reads', () => {
    for (const sampled_at of [null, 'soon']) {
      expect(accessoriesOf({ accessories: [{ ...SAID, sampled_at }] }, AT)[0]?.at).toBe(AT)
    }
  })

  it('leaves out a kind this box does not draw, and reads no key as none', () => {
    expect(accessoriesOf({ accessories: [{ ...SAID, kind: 'unknown' }, SAID] }, AT)).toEqual([
      WATCH,
    ])
    expect(accessoriesOf({}, AT)).toEqual([])
  })

  it('goes when a sample no longer lists it, and stays while there is no sample', () => {
    const prior = deviceFactsFrom(phone([SAID]), null, AT) as DeviceFacts
    expect(deviceFactsFrom(phone([]), prior, AT)?.accessories).toEqual([])
    expect(deviceFactsFrom(phone(null), prior, AT)?.accessories).toEqual([WATCH])
  })
})
