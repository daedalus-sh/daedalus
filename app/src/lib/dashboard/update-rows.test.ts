import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { ManualPin } from '../../host/contract/domains/images'
import type { ImageFreshness } from './images'

// The pins that are not a container's own image (fleet.manualPins), as rows,
// and which of them carry the Update button. Their notes are the controller's
// (`updates.changelog`, agent web/feeds).
//
// What would go wrong quietly: a commit pin rendered with a registry verdict it
// never had, a commit shown as forty characters, a row promising notes it has
// no source for.

const h = vi.hoisted(() => ({
  manual: {} as Record<string, ManualPin>,
  freshness: {} as Record<string, ImageFreshness>,
}))

vi.mock('../../host/contract/domains/images', () => ({
  imagePins: async () => ({}),
  manualPins: async () => h.manual,
}))

vi.mock('./images', () => ({
  imageFreshness: async (id: string) => h.freshness[id] ?? null,
  imageVersion: async () => ({ version: '9.9.9', source: 'pin', revision: 'c0ffee1' }),
}))

vi.mock('./image-repos', () => ({
  releaseSourceFor: async (container: string) =>
    container === 'edge' ? { repo: 'example/engine' } : { repo: 'example/postgres-notes' },
  curatedReleaseSource: (container: string) =>
    container === 'pg' ? { repo: 'example/postgres-notes' } : null,
  // The registry's kind for an upstream: postgres/postgres is read from
  // postgresql.org, as app/src/lib/feeds.json registers it.
  upstreamSource: (repo: string, branch: string | null) =>
    repo === 'postgres/postgres'
      ? { repo, kind: 'postgres' }
      : branch === null
        ? { repo }
        : { repo, branch },
}))

const { manualRows } = await import('./update-rows')

const pin = (over: Partial<ManualPin> = {}): ManualPin => ({
  image: 'docker.io/library/node:24-slim',
  repo: 'docker.io/library/node',
  tag: '24-slim',
  digest: 'sha256:aaaa',
  version: '24-slim',
  upstream: 'nodejs/node',
  branch: null,
  local: false,
  sources: [],
  parts: {},
  containers: [],
  note: null,
  pinnedIn: { repo: 'engine', path: 'nix/stacks/daedalus/build-agent.nix' },
  updatable: false,
  ceremony: null,
  majorCeremony: null,
  ...over,
})

const probe = (over: Partial<ImageFreshness> = {}): ImageFreshness => ({
  image: 'docker.io/library/node:24-slim',
  tag: '24-slim',
  pinnedDigest: 'sha256:aaaa',
  remoteDigest: 'sha256:aaaa',
  moved: false,
  remoteCreated: null,
  remoteVersion: null,
  newerTag: null,
  candidates: [],
  checkedAt: '2026-09-26T04:00:00Z',
  error: null,
  stale: false,
  unplaced: false,
  ...over,
})

const COMMIT = 'b553f84a32f580b4303297df5567f25912b59d93'

beforeEach(() => {
  h.manual = {}
  h.freshness = {}
})

describe('manualRows', () => {
  it('never compares an internal package version to the image publisher’s releases', async () => {
    h.manual = { edge: pin({ upstream: null, containers: ['edge'], version: '0.1.0' }) }
    expect((await manualRows())[0]?.hasNotes).toBe(false)
  })

  it('a local pin has notes, the configuration’s own history', async () => {
    const at = { repo: 'config', path: 'modules/m/m.nix' } as const
    h.manual = {
      mine: pin({
        ...{ image: null, repo: null, tag: null, digest: null },
        upstream: null,
        version: '2',
        local: true,
        pinnedIn: at,
      }),
      engine: pin({ upstream: null, version: '2', local: true }),
    }
    const rows = await manualRows()
    expect(rows.find((r) => r.container === 'mine')?.hasNotes).toBe(true)
    // Only the configuration's file is read: an engine pin is never local.
    expect(rows.find((r) => r.container === 'engine')?.hasNotes).toBe(false)
  })

  it('an image pin carries the probe verdict, the file it lives in, and no button', async () => {
    h.manual = { 'build-checks-node': pin() }
    h.freshness = { 'build-checks-node': probe({ moved: true, remoteDigest: 'sha256:bbbb' }) }
    const [r] = await manualRows()
    expect(r).toMatchObject({
      kind: 'manual',
      container: 'build-checks-node',
      verdict: 'tag-moved',
      running: { version: '24-slim', source: 'pin' },
      pinnedIn: { repo: 'engine', path: 'nix/stacks/daedalus/build-agent.nix' },
      hasNotes: true,
    })
    expect(r).toMatchObject({ updatable: false, target: null, candidates: [] })
  })

  it('a base the configuration pins carries the button, aimed like a container’s', async () => {
    const major = 'to a new major needs its chores run by hand'
    h.manual = {
      'nextcloud-ffmpeg': pin({
        image: 'docker.io/library/nextcloud:34',
        repo: 'docker.io/library/nextcloud',
        tag: '34',
        version: '34',
        containers: ['nextcloud-app'],
        pinnedIn: { repo: 'config', path: 'stacks/nextcloud/nextcloud.nix' },
        updatable: true,
        majorCeremony: major,
      }),
    }
    h.freshness = {
      'nextcloud-ffmpeg': probe({
        tag: '34',
        moved: true,
        newerTag: '35',
        candidates: ['35', '34'],
      }),
    }
    const [r] = await manualRows()
    expect(r).toMatchObject({
      updatable: true,
      tag: '34',
      // A moved channel re-pulls its own tag; the major is on the picker.
      target: '34',
      candidates: ['35', '34'],
      lockstep: [],
      ceremony: null,
      majorCeremony: major,
      pinnedIn: { repo: 'config', path: 'stacks/nextcloud/nextcloud.nix' },
    })
  })

  it('a commit pin shows the short commit and claims no registry verdict', async () => {
    h.manual = {
      'vector-store': pin({
        image: null,
        repo: null,
        tag: null,
        digest: null,
        version: COMMIT,
        upstream: 'example/connector',
        branch: 'main',
        pinnedIn: { repo: 'config', path: 'stacks/vector-store/vector-store.nix' },
      }),
    }
    // Even a stray probe row under the same id is not this pin's to read.
    h.freshness = { 'vector-store': probe({ newerTag: '25-slim' }) }
    const [r] = await manualRows()
    expect(r?.running).toEqual({ version: 'b553f84', source: 'pin', revision: 'b553f84' })
    expect(r?.freshness).toBeNull()
    expect(r?.verdict).toBe('unknown')
  })

  it('sorts behind first, then by id', async () => {
    h.manual = { a: pin(), b: pin(), c: pin() }
    h.freshness = { c: probe({ newerTag: '26-slim' }), a: probe() }
    expect((await manualRows()).map((r) => [r.container, r.verdict])).toEqual([
      ['c', 'newer-tag'],
      ['b', 'unknown'],
      ['a', 'current'],
    ])
  })

  it('parts and the note ride along; no upstream and no container means no notes', async () => {
    h.manual = {
      railpack: pin({
        upstream: null,
        parts: { cli: '0.39.0', mise: '2026.8.16' },
        note: 'as a set',
      }),
    }
    const [r] = await manualRows()
    expect(r).toMatchObject({ parts: { cli: '0.39.0', mise: '2026.8.16' }, note: 'as a set' })
    expect(r?.hasNotes).toBe(false)
  })
})
