import { describe, expect, it, vi } from 'vitest'
import type { Ctx } from '../ctx'

vi.mock('./index', () => ({
  siteEdit: vi.fn(async () => ({
    committed: { modules: { enabled: {}, web: {}, players: {}, hiddenProjects: {} } },
    desired: {
      modules: { enabled: { metube: false }, web: { pihole: { label: 'dns', public: null } } },
    },
  })),
  saveSiteEdit: vi.fn(async () => undefined),
}))

// Who writes the module keys (wave 6.5.5), and what the moved files hold.
const moved = vi.hoisted(() => ({
  inSite: true,
  modules: null as unknown,
  network: null as string | null,
}))
vi.mock('../../host/contract/domains/apply', () => ({
  moduleKeysInSite: async () => moved.inSite,
}))
vi.mock('./module-settings', () => ({ readModulesFile: async () => moved.modules }))
vi.mock('./network-edit', () => ({
  readCommittedNetwork: async () =>
    moved.network === null ? { kind: 'missing' } : { kind: 'read', text: moved.network },
}))

import { moduleSwitches } from './switches'

const exports: Record<string, unknown> = {
  'modules.json': { n8n: true, metube: true, traefik: true, tv: true, pihole: true },
  'switches.json': {
    structural: ['traefik', 'pihole'],
    why: { traefik: 'every published hostname rides it' },
    stacks: { tv: ['jellyfin', 'sonarr'] },
  },
  'publishing.json': {
    webApps: {
      n8n: { hostname: 'n8n.example', serviceName: 'n8n', aliases: [], exposeRemotely: true },
      jellyfin: { hostname: 'tv.example', serviceName: 'jellyfin', aliases: ['jf.example'] },
      // Dials a URL: no serviceName to match, found by its name.
      pihole: { hostname: 'pihole.example', serviceName: null, serviceUrl: 'http://x' },
      ha: { hostname: 'ha.example', serviceName: null, serviceUrl: 'http://x' },
      hermes: { hostname: 'hermes.example', serviceName: 'app-hermes' },
    },
    takenHostnames: [
      'n8n.example',
      'tv.example',
      'jf.example',
      'pihole.example',
      'ha.example',
      'hermes.example',
    ],
  },
  'images.json': { pins: { n8n: {}, metube: {}, jellyfin: {}, sonarr: {} } },
}

const ctx = {
  exportPath: (f: string) => f,
  site: { baseDomain: 'example' },
  snapshot: async ({
    path,
    decoder,
    fallback,
  }: {
    path: string
    decoder: (v: unknown, p: string) => unknown
    fallback: unknown
  }) => {
    const raw = exports[path]
    return raw === undefined
      ? { data: fallback, available: false }
      : { data: decoder(raw, ''), available: true }
  },
} as unknown as Ctx

describe('the switches', () => {
  it('names what each stack takes with it', async () => {
    const rows = await moduleSwitches(ctx)
    expect(rows.map((r) => r.id)).toEqual(['metube', 'n8n', 'pihole', 'traefik', 'tv'])
    const n8n = rows.find((r) => r.id === 'n8n')
    expect(n8n).toMatchObject({
      running: true,
      desired: true,
      switched: false,
      structural: false,
      containers: ['n8n'],
      hostnames: ['n8n.example'],
      web: [
        {
          name: 'n8n',
          hostname: 'n8n.example',
          label: 'n8n',
          public: true,
          aliases: [],
          committed: { label: null, public: null },
          desired: { label: null, public: null },
        },
      ],
    })
    // A multi-container stack: its members from the log registry, the
    // hostnames of every member, no container of the stack's own name.
    expect(rows.find((r) => r.id === 'tv')).toMatchObject({
      containers: ['jellyfin', 'sonarr'],
      hostnames: ['tv.example', 'jf.example'],
    })
    // A webApp with no serviceName is the module's by name, and carries the
    // document's word about it.
    expect(rows.find((r) => r.id === 'pihole')?.web).toEqual([
      {
        name: 'pihole',
        hostname: 'pihole.example',
        label: 'pihole',
        public: false,
        aliases: [],
        committed: { label: null, public: null },
        desired: { label: 'dns', public: null },
      },
    ])
    // A registry app's webApp belongs to no module.
    expect(rows.flatMap((r) => r.web.map((w) => w.name))).not.toContain('hermes')
    expect(rows.find((r) => r.id === 'metube')).toMatchObject({ desired: false, switched: true })
    expect(rows.find((r) => r.id === 'traefik')?.structural).toBe(true)
  })
})

describe('with the controller writing the module keys (wave 6.5.5)', () => {
  // After the move site.json holds no modules member; n8n's label lives in
  // modules.json and its reach in network.json.
  const files = () => {
    moved.inSite = false
    moved.modules = {
      managedBy: 'daedalus',
      version: 1,
      modules: { n8n: { enabled: true, parts: {}, settings: { label: 'flows' } } },
    }
    moved.network = JSON.stringify({
      managedBy: 'daedalus',
      version: 1,
      overrides: { http: { n8n: { reach: 'home' } } },
    })
  }

  it('reads what is committed from the moved files', async () => {
    files()
    try {
      const n8n = (await moduleSwitches(ctx)).find((r) => r.id === 'n8n')
      expect(n8n?.web[0]).toMatchObject({
        committed: { label: 'flows', public: false },
        desired: { label: 'flows', public: false },
      })
    } finally {
      moved.inSite = true
    }
  })
})
