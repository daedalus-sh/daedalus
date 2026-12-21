import { mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { afterAll, beforeAll, describe, expect, it, vi } from 'vitest'
import type { Ctx } from '../ctx'
import { saveSiteEdit, siteEdit } from './'
import { renderSiteFile, type SiteDocument } from './file'

// The GitHub block rides every path that renders site.json: the edit the
// Settings tabs read (siteEdit) and a saved edit. No settings tab knows the block, so each
// of these must carry it from the committed file. A path that dropped it would
// commit a site.json without the App, and the next rebuild would lose it.

const h = vi.hoisted(() => ({
  // What the running system says, via BoxSettings: the same box, no App.
  box: {
    general: {
      hostname: 'box',
      baseDomain: 'example.test',
      controlPlane: { label: 'ctl', previousLabel: null },
      timezone: 'UTC',
      owner: 'o',
      operator: { user: 'u', group: 'g' },
      reservedLabels: {},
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
      dns: { upstreams: ['1.1.1.1'] },
    },
    integrations: {
      mail: { sender: 's@example.test', alertTo: 'a@example.test' },
      cloudflare: { accountId: 'acc', zoneId: 'zone', tunnelId: 'tun' },
    },
  },
}))

vi.mock('../settings', () => ({ readBoxSettings: async () => h.box }))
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
  github: {
    app: {
      id: 123456,
      slug: 'box-daedalus',
      clientId: 'Iv23liExampleClient',
      htmlUrl: 'https://github.com/apps/box-daedalus',
      owner: 'o',
      ownerId: 42,
    },
    trustedAccounts: [],
  },
}

const COMMITTED_BYTES = renderSiteFile(committed)

/** The controller's draft store (`site.draft.*`), as JSON text in memory. */
function fakeCtx(): { ctx: Ctx; draft: { document: string | null } } {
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
  dir = mkdtempSync(join(tmpdir(), 'site-edit-'))
  writeFileSync(join(dir, 'site.json'), COMMITTED_BYTES)
  vi.stubEnv('SITE_PATH', dir)
})

afterAll(() => {
  vi.unstubAllEnvs()
  rmSync(dir, { recursive: true, force: true })
})

describe('the github block through the site edit paths', () => {
  it('is in the desired document, with nothing pending and the bytes unchanged', async () => {
    const { ctx } = fakeCtx()
    const edit = await siteEdit(ctx)
    expect(edit.desired.github).toEqual(committed.github)
    expect(edit.changes).toEqual([])
    expect(edit.render.before).toBe(COMMITTED_BYTES)
    expect(edit.render.after).toBe(COMMITTED_BYTES)
  })

  it('survives a saved edit, in the Apply render', async () => {
    const { ctx } = fakeCtx()
    const edit = await saveSiteEdit(ctx, { 'mail.alertTo': 'b@example.test' })
    const expected = renderSiteFile({
      ...committed,
      mail: { ...committed.mail, alertTo: 'b@example.test' },
    })
    expect(edit.changes).toEqual(['mail.alertTo'])
    expect(edit.desired.github).toEqual(committed.github)
    expect(edit.render.after).toBe(expected)
  })

  it('comes from the committed file, never from a stored draft', async () => {
    const { ctx, draft } = fakeCtx()
    // A draft saved before the App existed: its github block is stale.
    draft.document = JSON.stringify({
      ...committed,
      mail: { ...committed.mail, alertTo: 'b@example.test' },
      github: { app: null },
    })
    const edit = await siteEdit(ctx)
    expect(edit.changes).toEqual(['mail.alertTo'])
    expect(edit.desired.github).toEqual(committed.github)
    expect(edit.render.after).toContain('"slug": "box-daedalus"')
  })
})
