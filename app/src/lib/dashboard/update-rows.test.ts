import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { ManualPin } from '../../host/contract/domains/images'
import type { ImageFreshness } from './images'

// The pins that are not a container's own image (fleet.manualPins), as rows
// and as notes — and which of them carry the Update button.
//
// What would go wrong quietly: a commit pin rendered with a registry verdict it
// never had, a commit shown as forty characters, a base image's row asking
// GitHub about the CONTAINER it builds instead of the project it names — and a
// manual id that shares a name with a container reading the container's notes.
// The GitHub readers are mocked so each case can say exactly which repo, which
// version and which branch were asked about.

const h = vi.hoisted(() => ({
  manual: {} as Record<string, ManualPin>,
  freshness: {} as Record<string, ImageFreshness>,
  asked: [] as unknown[],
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

vi.mock('./local-pins', () => ({
  localNotes: async (container: string) => {
    h.asked.push({ kind: 'local', container })
    return { container, gap: null, build: null, repo: null }
  },
}))

vi.mock('./postgres', () => ({
  postgresGap: async (installed: string | null) => {
    h.asked.push({ kind: 'postgres', installed })
    return { installed, latest: null, behind: [], releases: [], note: null }
  },
}))

vi.mock('./github', () => ({
  EMPTY_GAP: { installed: null, latest: null, behind: [], releases: [], note: null },
  versionGap: async (repo: string, installed: string | null) => {
    h.asked.push({ kind: 'releases', repo, installed })
    return { installed, latest: null, behind: [], releases: [], note: null }
  },
  commitsSince: async (repo: string, sha: string | null, branch: string) => {
    h.asked.push({ kind: 'commits', repo, sha, branch })
    return { running: sha, builtOn: null, behind: [], note: null }
  },
}))

const { loadUpdateNotes, manualRows } = await import('./update-rows')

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
  h.asked = []
})

describe('manualRows', () => {
  it('never compares an internal package version to the image publisher’s releases', async () => {
    h.manual = { edge: pin({ upstream: null, containers: ['edge'], version: '0.1.0' }) }
    expect((await manualRows())[0]?.hasNotes).toBe(false)
    expect(await loadUpdateNotes('edge')).toMatchObject({ repo: null, gap: null })
    expect(h.asked).toEqual([])
  })

  it('a local pin has notes, the configuration’s own history, and asks no one else', async () => {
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
    await loadUpdateNotes('mine')
    expect(h.asked).toEqual([{ kind: 'local', container: 'mine' }])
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
      'litellm-pgvector': pin({
        image: null,
        repo: null,
        tag: null,
        digest: null,
        version: COMMIT,
        upstream: 'example/connector',
        branch: 'main',
        pinnedIn: { repo: 'config', path: 'stacks/litellm-pgvector/litellm-pgvector.nix' },
      }),
    }
    // Even a stray probe row under the same id is not this pin's to read.
    h.freshness = { 'litellm-pgvector': probe({ newerTag: '25-slim' }) }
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

describe('loadUpdateNotes for a manual pin', () => {
  it('reads the releases of its upstream at its own version', async () => {
    h.manual = { railpack: pin({ upstream: 'example/railpack', version: '0.39.0' }) }
    const n = await loadUpdateNotes('railpack')
    expect(h.asked).toEqual([{ kind: 'releases', repo: 'example/railpack', installed: '0.39.0' }])
    expect(n.repo).toBe('example/railpack')
    expect(n.build).toBeNull()
  })

  it('reads an image-tag version as the release number it starts with', async () => {
    h.manual = {
      'python-base': pin({ upstream: 'python/cpython', version: '3.14.11-slim' }),
      pgvector: pin({ upstream: 'pgvector/pgvector', version: 'v0.8.7' }),
      odd: pin({ upstream: 'example/odd', version: 'latest' }),
    }
    await loadUpdateNotes('python-base')
    await loadUpdateNotes('pgvector')
    await loadUpdateNotes('odd')
    expect(h.asked).toEqual([
      { kind: 'releases', repo: 'python/cpython', installed: '3.14.11' },
      { kind: 'releases', repo: 'pgvector/pgvector', installed: '0.8.7' },
      { kind: 'releases', repo: 'example/odd', installed: 'latest' },
    ])
  })

  it('an upstream registered as postgres reads the PostgreSQL gap of its number', async () => {
    h.manual = { 'pg-pgvector': pin({ upstream: 'postgres/postgres', version: '19.0-alpine' }) }
    const n = await loadUpdateNotes('pg-pgvector')
    expect(h.asked).toEqual([{ kind: 'postgres', installed: '19.0' }])
    expect(n.repo).toBe('postgres/postgres')
    expect(n.build).toBeNull()
  })

  it('a branch pin compares its FULL commit on that branch', async () => {
    h.manual = {
      'litellm-pgvector': pin({ version: COMMIT, upstream: 'example/connector', branch: 'main' }),
    }
    const n = await loadUpdateNotes('litellm-pgvector')
    expect(h.asked).toEqual([
      { kind: 'commits', repo: 'example/connector', sha: COMMIT, branch: 'main' },
    ])
    expect(n.gap).toBeNull()
  })

  it("without an upstream it borrows the first container's source, at the pin's version", async () => {
    h.manual = {
      'pg-pgvector': pin({ upstream: null, version: '18.4-alpine', containers: ['pg'] }),
    }
    await loadUpdateNotes('pg-pgvector')
    expect(h.asked).toEqual([
      { kind: 'releases', repo: 'example/postgres-notes', installed: '18.4-alpine' },
    ])
  })

  it('a name that is not a manual pin is read as a container', async () => {
    await loadUpdateNotes('pg')
    // The container's own running version, not any pin's.
    expect(h.asked).toEqual([
      { kind: 'releases', repo: 'example/postgres-notes', installed: '9.9.9' },
    ])
  })
})
