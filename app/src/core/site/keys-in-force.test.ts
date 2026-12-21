import { mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { afterAll, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import type { Ctx } from '../ctx'
import { saveSiteEdit, siteEdit } from './'
import { renderSiteFile, type SiteDocument } from './file'

// After the Apply that moved the module keys out of site.json (wave 6.5.5,
// `modulesWriter = "core"`), the draft from before the move still holds them,
// with the values that moved. Compared with a site.json that no longer holds
// them it read as a change, and every page showed the Apply bar for it. What
// is compared is what is in force: the document where it holds a key, the
// files where it is silent.

const h = vi.hoisted(() => ({ writer: 'core' as 'core' | 'legacy' }))

vi.mock('../../host/contract/domains/apply', () => ({
  applyExport: async () => ({ owner: 'node', modulesWriter: h.writer }),
  moduleKeysInSite: async () => h.writer === 'legacy',
}))
vi.mock('../../lib/repo/settings', () => ({
  SETTING_KEYS: { siteCommit: 'site.commit' },
}))

const committed: SiteDocument = {
  schemaVersion: 1,
  identity: {
    hostname: 'box',
    baseDomain: 'example.test',
    controlPlane: 'ctl',
    controlPlanePrevious: null,
    timezone: 'UTC',
    owner: 'o',
    operator: { user: 'u', group: 'g' },
  },
  network: {
    lanIp: '10.0.0.2',
    interface: 'eth0',
    gateway: '10.0.0.1',
    wanHost: 'box.example.test',
    ddns: { host: 'box.example.test', interval: '300s' },
    dhcp: {
      active: true,
      router: '10.0.0.1',
      start: '10.0.0.100',
      end: '10.0.0.200',
      leaseTime: '8h',
    },
    dnsUpstreams: ['1.1.1.1'],
    dailyResetAt: '',
  },
  mail: { sender: 's@example.test', alertTo: 'a@example.test' },
  cloudflare: { accountId: 'acc', zoneId: 'zone', tunnelId: 'tun' },
  oidc: { issuer: '', clientId: '', name: '' },
  developer: { engineOverride: false },
  commits: { author: 'box' },
  modules: { enabled: {}, web: {}, players: {}, hiddenProjects: {} },
  github: { app: null, trustedAccounts: [] },
}

const ALICE = { name: 'alice', uuid: '00000000-0000-0000-0000-000000000001', op: true }

/** What the move wrote: the switches, the roster and a label in modules.json, a reach in network.json. */
const MODULES = {
  managedBy: 'daedalus',
  version: 1,
  modules: {
    'hermes-agent': { enabled: false, parts: {}, settings: {} },
    minecraft: { enabled: true, parts: {}, settings: { players: [ALICE] } },
    n8n: { enabled: false, parts: {}, settings: { label: 'flows' } },
    'stirling-pdf': { enabled: true, parts: {}, settings: {} },
  },
}
const NETWORK = {
  managedBy: 'daedalus',
  version: 1,
  overrides: { http: { n8n: { reach: 'home' } } },
}

/** The draft from before the move: the same values, in site.json's shape. */
const STALE: SiteDocument = {
  ...committed,
  modules: {
    enabled: { 'hermes-agent': false, n8n: false, 'stirling-pdf': true },
    web: { n8n: { label: 'flows', public: false } },
    players: { minecraft: [ALICE] },
    hiddenProjects: {},
  },
}

function fakeCtx(): { ctx: Ctx; draft: { document: string | null } } {
  // The controller's draft store (`site.draft.*`), as JSON text in memory.
  const draft = { document: null as string | null, revision: 0 }
  const ctx = {
    controller: {
      call: async (m: string, p?: { expected: number; document: string | null }) => {
        if (m === 'site.draft.read') return { owner: 'store', ...draft }
        if (m === 'site.draft.write' && p !== undefined) {
          if (p.expected !== draft.revision) return { outcome: 'conflict', owner: 'store' }
          draft.revision += 1
          draft.document = p.document
          return { outcome: 'written', owner: 'store', revision: draft.revision }
        }
        throw new Error(`unexpected ${m}`)
      },
    },
  } as unknown as Ctx
  return { ctx, draft }
}

let dir = ''

beforeAll(() => {
  dir = mkdtempSync(join(tmpdir(), 'keys-in-force-'))
  writeFileSync(join(dir, 'site.json'), renderSiteFile(committed, { withModules: false }))
  writeFileSync(join(dir, 'modules.json'), JSON.stringify(MODULES))
  writeFileSync(join(dir, 'network.json'), JSON.stringify(NETWORK))
  vi.stubEnv('SITE_PATH', dir)
})

afterAll(() => {
  vi.unstubAllEnvs()
  rmSync(dir, { recursive: true, force: true })
})

beforeEach(() => {
  h.writer = 'core'
})

describe('a draft holding the keys a migrating Apply moved', () => {
  it('is no change, so no bar', async () => {
    const { ctx, draft } = fakeCtx()
    draft.document = JSON.stringify(STALE)
    const edit = await siteEdit(ctx)
    expect(edit.changes).toEqual([])
    expect(edit.moduleChanges).toEqual([])
  })

  it('is dropped by the next save that leaves nothing differing', async () => {
    const { ctx, draft } = fakeCtx()
    draft.document = JSON.stringify(STALE)
    // An edit put back to the committed value: nothing differs, so the
    // draft goes, keys and all.
    await saveSiteEdit(ctx, { 'mail.alertTo': 'b@example.test' })
    expect(draft.document).not.toBeNull()
    const edit = await saveSiteEdit(ctx, { 'mail.alertTo': committed.mail.alertTo })
    expect(edit.changes).toEqual([])
    expect(draft.document).toBeNull()
  })

  it('still shows a value that differs from the files', async () => {
    const { ctx, draft } = fakeCtx()
    draft.document = JSON.stringify({
      ...STALE,
      modules: { ...STALE.modules, enabled: { ...STALE.modules.enabled, n8n: true } },
    })
    const edit = await siteEdit(ctx)
    expect(edit.changes).toEqual(['modules.enabled'])
    expect(edit.moduleChanges).toEqual(['n8n on'])
  })

  it('still shows the cog putting a moved value back to the host’s word', async () => {
    const { ctx, draft } = fakeCtx()
    draft.document = JSON.stringify({
      ...STALE,
      modules: { ...STALE.modules, web: { n8n: { label: null, public: null } } },
    })
    const edit = await siteEdit(ctx)
    expect(edit.changes).toEqual(['modules.web'])
    expect(edit.moduleChanges).toEqual(['n8n at its own name', 'n8n exposed as the host says'])
  })

  it('is compared as written while site.json holds the keys', async () => {
    h.writer = 'legacy'
    const { ctx, draft } = fakeCtx()
    draft.document = JSON.stringify(STALE)
    const edit = await siteEdit(ctx)
    expect(edit.changes).toEqual(['modules.enabled', 'modules.web', 'modules.players'])
  })
})
