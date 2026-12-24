import { describe, expect, it } from 'vitest'
import type { ModuleSwitch } from '../module-switch'
import type { Catalog, CatalogEntry, CatalogNeed } from '../operation-types'
import {
  dependentsOf,
  installPreview,
  keepsData,
  packageDiff,
  removePreview,
  setupProgress,
  shelves,
  stateOf,
} from './catalog'

const need = (target: string, by: string | null, missing = 'block'): CatalogNeed => ({
  need: target,
  kind: 'module',
  target,
  by,
  candidates: [target],
  missing,
  reason: `uses ${target}`,
  met: by !== null,
})

const entry = (over: Partial<CatalogEntry>): CatalogEntry => ({
  name: 'X',
  icon: 'x',
  kind: 'app',
  form: 'app',
  enabled: true,
  needs: [],
  setup: [],
  parts: [],
  impact: { runs: [], units: [] },
  retained: { state: [], databases: [], slots: [] },
  ...over,
})

const sw = (id: string, running: boolean, desired = running, switched = false): ModuleSwitch => ({
  id,
  running,
  desired,
  switched,
  structural: false,
  containers: [],
  hostnames: [],
  web: [],
})

const catalog: Catalog = {
  entries: {
    myspeed: entry({
      name: 'MySpeed',
      enabled: false,
      impact: { runs: ['myspeed'], units: [] },
      retained: { state: ['myspeed'], databases: [], slots: [] },
      setup: [
        {
          id: 'schedule',
          text: 'Move it off the hour.',
          url: null,
          values: { cron: '7 * * * *' },
          slot: null,
          verify: 'Minute is not 0.',
          state: 'manual',
        },
      ],
    }),
    'tracker-mcp': entry({
      name: 'Tracker',
      kind: 'feature',
      form: 'connector',
      needs: [need('litellm', 'litellm')],
      setup: [
        {
          id: 'key',
          text: 'Create a key.',
          url: 'https://tracker.example.com/settings/api',
          values: {},
          slot: 'env.sops',
          verify: null,
          state: 'missing',
        },
      ],
    }),
    litellm: entry({ name: 'LiteLLM', kind: 'infrastructure' }),
    'open-webui': entry({
      name: 'Open WebUI',
      enabled: false,
      needs: [need('litellm', null), need('pgvector', null, 'degrade')],
    }),
    media: entry({ name: 'Media', form: 'package', parts: ['tv', 'seerr'] }),
    tv: entry({ name: 'TV' }),
    seerr: entry({ name: 'Seerr', enabled: false }),
    ryot: entry({ name: 'Ryot', needs: [need('tv', 'tv', 'degrade')] }),
  },
}

const at = (id: string): CatalogEntry => {
  const e = catalog.entries[id]
  if (e === undefined) throw new Error(id)
  return e
}

describe('the catalog', () => {
  it('shelves apps, connectors and packages by name', () => {
    const s = shelves(catalog)
    expect(s.connectors.map((x) => x.id)).toEqual(['tracker-mcp'])
    expect(s.packages.map((x) => x.id)).toEqual(['media'])
    expect(s.apps.map((x) => x.id)).toEqual([
      'litellm',
      'myspeed',
      'open-webui',
      'ryot',
      'seerr',
      'tv',
    ])
  })

  it('reads the draft over the export', () => {
    expect(stateOf('myspeed', at('myspeed'), [sw('myspeed', false, true)])).toEqual({
      running: false,
      desired: true,
      structural: false,
    })
    expect(stateOf('myspeed', at('myspeed'), []).desired).toBe(false)
  })

  it('refuses an install while a blocking need is unmet, unless the draft brings it', () => {
    const owui = at('open-webui')
    const p = installPreview(owui, [])
    expect(p.refused).toBe(true)
    expect(p.unmet.map((n) => n.target)).toEqual(['litellm'])
    expect(p.degraded.map((n) => n.target)).toEqual(['pgvector'])
    expect(installPreview(owui, [sw('litellm', false, true)]).refused).toBe(false)
    const speed = installPreview(at('myspeed'), [])
    expect(speed.refused).toBe(false)
    expect(speed.runs).toEqual(['myspeed'])
    expect(speed.setup[0]?.values).toEqual({ cron: '7 * * * *' })
  })

  it('refuses a removal something on needs, and says what stays', () => {
    const gw = removePreview('litellm', catalog)
    expect(gw?.refused).toBe(true)
    expect(gw?.blocking.map((d) => d.id)).toEqual(['tracker-mcp'])
    const tv = removePreview('tv', catalog)
    expect(tv?.refused).toBe(false)
    expect(tv?.degrading.map((d) => d.id)).toEqual(['ryot'])
    const speed = removePreview('myspeed', catalog)
    expect(speed?.retained.state).toEqual(['myspeed'])
    expect(keepsData(at('myspeed').retained)).toBe(true)
    expect(keepsData(at('tv').retained)).toBe(false)
    expect(removePreview('nope', catalog)).toBeNull()
    expect(dependentsOf('litellm', catalog).map((d) => d.id)).toEqual(['tracker-mcp'])
  })

  it('previews a package as its members, keeping choices and shared members', () => {
    // Installing: only the member that is off changes.
    expect(packageDiff('media', catalog, [], true)).toEqual({
      changes: { seerr: true },
      retained: {},
      explicit: [],
    })
    // Removing: tv stays, ryot needs it; seerr is already off.
    expect(packageDiff('media', catalog, [], false)).toEqual({
      changes: {},
      retained: { tv: ['ryot'] },
      explicit: [],
    })
    // A member the operator switched keeps its choice.
    expect(packageDiff('media', catalog, [sw('seerr', false, false, true)], true)).toEqual({
      changes: {},
      retained: {},
      explicit: ['seerr'],
    })
    expect(packageDiff('tv', catalog, [], true)).toBeNull()
  })

  it('counts the setup the box sees done', () => {
    const p = setupProgress(at('tracker-mcp').setup)
    expect(p).toMatchObject({ done: 0, total: 1 })
    expect(p.next?.id).toBe('key')
    expect(setupProgress([]).next).toBeNull()
  })
})
