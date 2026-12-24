import { describe, expect, it } from 'vitest'
import type { UpdatesData } from '../modules/system/data/updates'
import type { ReleaseNote } from './dashboard/github'
import { breaksOf, carried, dateOf, numberOf, pinsOf, readGap, stepAt } from './updates'

const row = (container: string, tag: string, target: string | null, more = {}) => ({
  kind: 'container',
  container,
  tag,
  target,
  running: { version: null, source: 'unknown', revision: null },
  freshness: null,
  verdict: target === null ? 'current' : target === tag ? 'tag-moved' : 'newer-tag',
  updatable: true,
  lockstep: [],
  candidates: [],
  ceremony: null,
  majorCeremony: null,
  image: `ghcr.io/x/${container}`,
  ...more,
})
const data = (rows: unknown[], groups: unknown[]) =>
  ({ rows, manual: [], groups }) as unknown as UpdatesData
const note = (version: string, sections: ReleaseNote['sections'] = []): ReleaseNote => ({
  version,
  date: '2026-12-21',
  url: '',
  sections,
  truncated: false,
})

describe('versions', () => {
  const pins = pinsOf(
    data(
      [
        row('immich', 'v3.4.3', 'v4.0.1', { lockstep: ['immich-ml'] }),
        row('immich-ml', 'v3.4.3', 'v4.0.1'),
        row('immich-db', '19', '19', { updatable: false }),
        row('alloy', '1.0.0', null),
      ],
      [
        { id: 'alloy', label: 'Alloy', icon: null, members: ['c:alloy'] },
        {
          id: 'immich',
          label: 'Immich',
          icon: '/i.svg',
          members: ['c:immich-db', 'c:immich', 'c:immich-ml'],
        },
      ],
    ),
  )
  it('puts what is ready first, then what is held, then the rest', () => {
    expect(pins.map((p) => [p.name, p.of, p.from, p.to, p.held])).toEqual([
      ['Immich', null, '3.4.3', '4.0.1', false],
      ['Immich ml', 'Immich', '3.4.3', '4.0.1', false],
      ['Immich db', 'Immich', '19', 'a new build', true],
      ['Alloy', null, '1.0.0', 'a new build', false],
    ])
  })
  it('knows a new major needs care, and who moves with whom', () => {
    expect(pins[0]?.careful).toBe(true)
    expect([...carried(pins)]).toEqual(['immich-ml'])
  })
})

describe('notes', () => {
  const gap = {
    installed: '3.4.3',
    latest: 'v4.0.1',
    behind: ['v4.0.0', 'v4.0.1'],
    note: null,
    releases: [
      note('v4.0.1'),
      note('v4.0.0', [{ name: '⚠️ Breaking Changes', items: ['It is stricter'] }]),
      note('v3.4.3'),
    ],
  }
  it('reads up to the version that was chosen', () => {
    expect(readGap(gap, 'v4.0.0').ahead.map((r) => r.version)).toEqual(['v4.0.0'])
    expect(readGap(gap, null).ahead.length).toBe(2)
    expect(readGap(gap, null).mine?.version).toBe('v3.4.3')
  })
  it('takes out what can break', () => {
    expect(breaksOf(readGap(gap, null).ahead)).toEqual([
      { version: '4.0.0', says: 'It is stricter' },
    ])
  })
  it('reads a number out of a tag, a day, and a step', () => {
    expect(numberOf('v3.15.3-slim')).toBe('3.15.3')
    expect(dateOf('2026-12-21', new Date('2026-12-23'))).toBe('21 Dec')
    expect(dateOf('2025-12-21', new Date('2026-12-23'))).toBe('21 Dec 2025')
    expect(stepAt('snapshotting')).toBe(stepAt('switching'))
  })
})
