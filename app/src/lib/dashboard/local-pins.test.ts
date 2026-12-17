import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { LocalPinFacts } from '../../host/contract/domains/repo'
import { localGap, localNotes, NOT_YET, UNASKABLE, UNREAD } from './local-pins'

// The same cases as the controller's (agent/src/service/web/feeds/local.rs
// tests): the two build one answer from one set of facts.

const repo = vi.hoisted(() => ({ localPins: {} as Record<string, LocalPinFacts> }))
vi.mock('../../host/contract/domains/repo', () => ({
  repoFacts: async () => ({ data: { localPins: repo.localPins } }),
}))

const since = (n: number): LocalPinFacts => ({
  path: 'm.nix',
  version: '2',
  sources: ['src'],
  state: 'read',
  since: { rev: 'a'.repeat(40), committedAt: '2026-11-04T14:29:50-03:00' },
  commits: Array.from({ length: n }, (_, i) => ({
    rev: String(i).padStart(40, '0'),
    committedAt: `2026-12-${String(1 + (i % 28)).padStart(2, '0')}T10:00:00-03:00`,
    subject: `change ${String(i)}`,
  })),
})

describe('localGap', () => {
  it('is oldest first with short ids', () => {
    const g = localGap(since(2), 'm.nix', '2')
    expect(g.running).toBe('aaaaaaa')
    expect(g.builtOn).toBe('2026-11-04')
    expect(g.behind.map((c) => c.subject)).toEqual(['change 1', 'change 0'])
    expect(g.behind[0]?.sha).toBe('0000000')
    expect(g.behind[1]?.date).toBe('2026-12-01')
    expect(g.behind.every((c) => c.url === '')).toBe(true)
    expect(g.note).toBeNull()
  })

  it('keeps the newest when there are more than it shows', () => {
    const g = localGap(since(101), 'm.nix', '2')
    expect(g.behind).toHaveLength(100)
    expect(g.behind.at(-1)?.subject).toBe('change 0')
    expect(g.note).toBe('more than 100 commits since; the newest 100 are shown')
  })

  it('says why there are no commits', () => {
    expect(localGap(null, 'm.nix', '2').note).toBe(UNREAD)
    const state = (s: LocalPinFacts['state']) =>
      localGap({ ...since(0), state: s, since: null }, 'm.nix', '2').note
    expect(state('unread')).toBe(UNREAD)
    expect(state('unaskable')).toBe(UNASKABLE)
    expect(state('no-since')).toBe('no commit to m.nix sets its version line to "2"')
  })
})

describe('localNotes', () => {
  const pin = {
    version: '2',
    sources: ['src'],
    pinnedIn: { repo: 'config', path: 'm.nix' },
  } as Parameters<typeof localNotes>[1]

  beforeEach(() => {
    repo.localPins = {}
  })

  it('reads the snapshot for this pin', async () => {
    repo.localPins = { mine: since(1) }
    const n = await localNotes('mine', pin)
    expect(n).toMatchObject({ container: 'mine', gap: null, repo: null })
    expect(n.build?.behind).toHaveLength(1)
  })

  it('is not read yet when the snapshot has none, another version or other sources', async () => {
    expect((await localNotes('mine', pin)).build?.note).toBe(NOT_YET)
    repo.localPins = { mine: { ...since(1), version: '1' } }
    expect((await localNotes('mine', pin)).build?.note).toBe(NOT_YET)
    repo.localPins = { mine: { ...since(1), sources: [] } }
    expect((await localNotes('mine', pin)).build?.note).toBe(NOT_YET)
  })
})
