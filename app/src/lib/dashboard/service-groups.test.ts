import { existsSync } from 'node:fs'
import { join } from 'node:path'
import { describe, expect, it } from 'vitest'
import { type Facts, ICON_FILES, serviceGroups } from './service-groups'

// The grouping System › Updates draws: a stack is one decision, a bundle stack
// is not, and a pin that is not a container belongs to what it builds. The
// ids below are a box's modules as a fixture: what they declare comes in
// `facts`, as /export/updates.json carries it, never from the engine's tables.

const stacks = {
  album: ['album', 'album-postgres', 'album-redis', 'album-learning'],
  screens: ['jellyfin', 'radarr', 'sonarr'],
  'app-db': ['pg', 'app-db-exporter'],
}

const facts: Facts = {
  album: { label: 'Album', icon: 'icon-album.svg' },
  tuner: { label: 'Tuner', icon: 'icon-tuner.svg', with: 'screens' },
  asker: { label: 'Asker', icon: 'icon-asker.svg', with: 'screens' },
  'pantry-mcp': { label: 'Pantry MCP', icon: 'icon-grocy.svg', with: 'grocy' },
  'notes-mcp': { label: 'Notes MCP', icon: 'icon-grocy.svg' },
  lab: { label: 'lab results', icon: 'icon-lab.svg' },
}

describe('serviceGroups', () => {
  it('keeps the private enrollment history separate from the shared broker build', () => {
    const rows = serviceGroups({ daedalus: ['daedalus-vpn'] }, [
      { kind: 'manual', container: 'daedalus-enrollment', containers: [], engine: false },
      { kind: 'manual', container: 'daedalus-edge', containers: ['daedalus-vpn'], engine: true },
    ])
    expect(rows).toEqual([
      {
        id: 'daedalus-enrollment',
        label: 'Enrollment helpers',
        icon: '/icon.svg',
        members: ['m:daedalus-enrollment'],
      },
      { id: 'daedalus', label: 'Daedalus', icon: '/icon.svg', members: ['m:daedalus-edge'] },
    ])
  })

  it('gives the native Avahi release its own icon and update row', () => {
    const rows = serviceGroups({}, [
      { kind: 'manual', container: 'avahi', containers: [], engine: false },
    ])
    expect(rows).toEqual([
      { id: 'avahi', label: 'Avahi', icon: '/icon-avahi.svg', members: ['m:avahi'] },
    ])
  })

  it('folds a stack into one group and leaves a lone container its own', () => {
    const g = serviceGroups(
      stacks,
      [
        { kind: 'container', container: 'album' },
        { kind: 'container', container: 'album-redis' },
        { kind: 'container', container: 'traefik' },
      ],
      facts,
    )
    expect(g.map((x) => [x.id, x.members])).toEqual([
      ['album', ['c:album', 'c:album-redis']],
      ['traefik', ['c:traefik']],
    ])
    expect(g[0]?.icon).toBe('/icon-album.svg')
    expect(g[0]?.label).toBe('Album')
  })

  it('keeps the TV stack whole and folds the modules that declare it into it', () => {
    const g = serviceGroups(
      stacks,
      [
        { kind: 'container', container: 'jellyfin' },
        { kind: 'container', container: 'radarr' },
        { kind: 'container', container: 'tuner' },
        { kind: 'container', container: 'asker' },
        { kind: 'container', container: 'mcp-grocy' },
        { kind: 'container', container: 'grocy' },
      ],
      facts,
    )
    expect(g.map((x) => [x.id, x.members])).toEqual([
      ['screens', ['c:jellyfin', 'c:radarr', 'c:tuner', 'c:asker']],
      ['mcp-grocy', ['c:mcp-grocy']],
      ['grocy', ['c:grocy']],
    ])
    expect(g[0]?.icon).toBe('/icon-jellyfin.svg')
  })

  it('folds a sidecar stack into the service its module names', () => {
    const g = serviceGroups(
      { 'pantry-mcp': ['mcp-grocy'] },
      [
        { kind: 'container', container: 'mcp-grocy' },
        { kind: 'container', container: 'grocy' },
      ],
      facts,
    )
    expect(g.map((x) => [x.id, x.members])).toEqual([['grocy', ['c:mcp-grocy', 'c:grocy']]])
  })

  it('titles and draws a module that folds nowhere by its own name and mark', () => {
    const g = serviceGroups(
      { 'notes-mcp': ['mcp-notes'] },
      [{ kind: 'container', container: 'mcp-notes' }],
      facts,
    )
    expect(g).toEqual([
      { id: 'notes-mcp', label: 'Notes MCP', icon: '/icon-grocy.svg', members: ['c:mcp-notes'] },
    ])
  })

  it('keeps the engine’s own title where it has one', () => {
    const g = serviceGroups(stacks, [{ kind: 'container', container: 'pg' }], {
      'app-db': { label: 'App database', icon: 'icon-x.svg' },
    })
    expect(g[0]?.label).toBe('Postgres')
    expect(g[0]?.icon).toBe('/icon-postgres.svg')
  })

  it('files a manual pin under the service it builds, and the engine’s under daedalus', () => {
    const g = serviceGroups(stacks, [
      { kind: 'container', container: 'app-db-exporter' },
      { kind: 'manual', container: 'pg-pgvector', containers: ['pg'], engine: true },
      {
        kind: 'manual',
        container: 'app-daedalus-node',
        containers: ['app-daedalus'],
        engine: true,
      },
      { kind: 'manual', container: 'railpack', containers: [], engine: true },
    ])
    expect(g.map((x) => [x.id, x.label, x.members])).toEqual([
      ['app-db', 'Postgres', ['c:app-db-exporter', 'm:pg-pgvector']],
      ['daedalus', 'Daedalus', ['m:app-daedalus-node', 'm:railpack']],
    ])
    expect(g[0]?.icon).toBe('/icon-postgres.svg')
  })

  it('keeps a container and a manual pin of the same name apart', () => {
    const g = serviceGroups(
      {},
      [
        { kind: 'container', container: 'lab' },
        { kind: 'manual', container: 'lab', containers: ['lab'], engine: false },
      ],
      facts,
    )
    expect(g).toHaveLength(1)
    expect(g[0]?.members).toEqual(['c:lab', 'm:lab'])
    expect(g[0]?.label).toBe('lab results')
  })

  it('draws a monogram (null) for a service with no icon', () => {
    const g = serviceGroups({}, [{ kind: 'container', container: 'speedtest-tracker' }])
    expect(g[0]?.icon).toBeNull()
    expect(g[0]?.label).toBe('Speedtest Tracker')
  })
})

describe('ICON_FILES', () => {
  it('names only files that exist under public/', () => {
    const missing = Object.values(ICON_FILES).filter(
      (p) => !existsSync(join(__dirname, '../../../public', p)),
    )
    expect(missing).toEqual([])
  })
})
