import { createHash } from 'node:crypto'
import { mkdtemp, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { Ctx } from '../core/ctx'
import { type NodeForFile, renderNodesFile } from '../lib/nodes-file'

// site/nodes.json with the controller as its writer (wave 6.3.3): the Apply
// hands the table to the controller first and never carries the file; the
// bar measures the committed file against the built one; a file that is not
// the table blocks the Apply. The controller here is a fake that "commits" by
// writing the site dir, as the helper's commit would; nodes-file.sh and its
// lock are tested against real git in nix/tests/host-scripts.

const h = vi.hoisted(() => ({
  writer: 'core' as 'legacy' | 'core',
  built: { sha256: null as string | null, nodes: [] as unknown[] },
  wanted: [] as NodeForFile[],
}))

vi.mock('./contract/domains/nodes', () => ({
  nodesExport: async () => ({ writer: h.writer, built: h.built }),
}))
vi.mock('../lib/repo/apps', () => ({ listApps: async () => [] }))
vi.mock('../lib/apps/manifest-map', () => ({
  driftOf: () => [],
  toRegistryExport: () => ({ schemaVersion: 3, apps: {} }),
}))
vi.mock('./nix-manifest', () => ({ manifestEntries: async () => [] }))
vi.mock('./contract/domains/apps', () => ({
  nixApps: async () => ({
    available: false,
    data: { nixManaged: {}, operatorSecretApps: [], operatorSecretHashes: {} },
  }),
}))
vi.mock('../lib/repo/nodes', () => ({
  nodesForFile: async () => h.wanted,
  fileRows: async () =>
    h.wanted.map((n) => ({ id: n.id, state: 'approved', os: n.os, hostname: n.name, policy: {} })),
}))
vi.mock('../core/ctx', () => ({ makeCtx: async () => ({}) }))
// No network.json and no network edit: the file is neither read nor written.
vi.mock('../core/site/network-edit', () => ({
  networkApply: async () => ({ file: { kind: 'missing' }, member: undefined, planned: null }),
}))
vi.mock('../core/site', () => ({
  siteEdit: async () => ({ changes: [], render: { after: '{}\n' } }),
  renderSiteMeta: async () => ({ 'README.md': '# site\n', 'daedalus.json': '{}\n' }),
}))
vi.mock('../lib/repo/settings', () => ({
  readSetting: async () => false,
  SETTING_KEYS: { siteCommit: 'site.commit' },
}))

const node = (id: string, name: string, offer: boolean): NodeForFile => ({
  id,
  name,
  os: 'linux',
  providers: { lemonade: { port: 13305, offer } },
})
const sha = (s: string) => createHash('sha256').update(s, 'utf8').digest('hex')

let dir: string
let site: string
let calls: { m: string; p: Record<string, unknown> }[]
/** What the fake controller answers `nodes.write_file`, in turn; `commit` writes the table. */
let writes: ('commit' | 'stale' | 'fail')[]
const previous: Record<string, string | undefined> = {}

const ctx = {
  controller: {
    call: async (m: string, p: Record<string, unknown>) => {
      calls.push({ m, p })
      if (m === 'root.follow') return { run: { outcome: null, detail: '' } }
      if (m === 'nodes.write_file') {
        const w = writes.shift() ?? 'commit'
        if (w === 'fail') throw new Error('the controller is not answering')
        if (w === 'stale')
          return {
            outcome: 'stale',
            commit: null,
            sha256: null,
            fields: [],
            conflicts: [],
            detail: 'stale',
            run: 'n',
          }
        const text = renderNodesFile(h.wanted)
        await writeFile(join(site, 'nodes.json'), text)
        return {
          outcome: 'committed',
          commit: 'c'.repeat(40),
          sha256: sha(text),
          fields: [],
          conflicts: [],
          detail: '',
          run: 'n',
        }
      }
      return { run: 'r1', verb: 'apply', outcome: null, detail: '', verbs: [] }
    },
  },
} as unknown as Pick<Ctx, 'controller'>

beforeEach(async () => {
  dir = await mkdtemp(join(tmpdir(), 'nodes-core-'))
  site = await mkdtemp(join(tmpdir(), 'nodes-core-site-'))
  for (const k of ['VERBS_DIR', 'SITE_PATH']) previous[k] = process.env[k]
  process.env.VERBS_DIR = dir
  process.env.SITE_PATH = site
  calls = []
  writes = []
  h.writer = 'core'
  h.wanted = [node('00000000000000f1', 'gaming-pc', true)]
  // Built from the file before this machine offered lemonade.
  const old = renderNodesFile([node('00000000000000f1', 'gaming-pc', false)])
  h.built = { sha256: sha(old), nodes: JSON.parse(old).nodes }
  await writeFile(join(site, 'nodes.json'), old)
})

afterEach(async () => {
  for (const [k, v] of Object.entries(previous)) {
    if (v === undefined) delete process.env[k]
    else process.env[k] = v
  }
  await rm(dir, { recursive: true, force: true })
  await rm(site, { recursive: true, force: true })
})

async function fresh() {
  vi.resetModules()
  return { flow: await import('./apply-flow'), sync: await import('./nodes-file-sync') }
}

const applies = () => calls.filter((c) => c.m === 'root.run' && c.p.verb === 'apply')
const filesOf = (n: number) =>
  Object.keys(
    (JSON.parse(String(applies()[n]?.p.payload)) as { files: Record<string, string> }).files,
  ).sort()

describe('the controller as the writer of nodes.json', () => {
  it('blocks the bar while the committed file is not the table', async () => {
    const { flow } = await fresh()
    const c = await flow.nodesChange()
    expect(c.text).toBeNull()
    expect(c.fields.join(' ')).toContain('does not hold the machines yet')
  })

  it('syncs before an Apply, which carries no nodes.json and names the change from the built file', async () => {
    const { flow } = await fresh()
    const base = sha(renderNodesFile([node('00000000000000f1', 'gaming-pc', false)]))
    const out = await flow.runApply(ctx, 'santiago')
    expect(out).toMatchObject({
      ok: true,
      changed: [{ name: 'nodes', fields: ['gaming-pc offers lemonade'] }],
    })
    const write = calls.find((c) => c.m === 'nodes.write_file')
    expect(write?.p).toMatchObject({ base, actor: 'santiago' })
    expect(write?.p.rows).toEqual([
      { id: '00000000000000f1', state: 'approved', os: 'linux', hostname: 'gaming-pc', policy: {} },
    ])
    expect(filesOf(0)).toEqual(['README.md', 'apps.json', 'daedalus.json'])
  })

  it('reads the base again when another commit landed', async () => {
    writes = ['stale', 'commit']
    const { sync } = await fresh()
    const r = await sync.syncNodesFile(ctx, 'santiago')
    expect(r.answer?.outcome).toBe('committed')
    expect(calls.filter((c) => c.m === 'nodes.write_file')).toHaveLength(2)
  })

  it('asks nothing when the committed file is already the table', async () => {
    await writeFile(join(site, 'nodes.json'), renderNodesFile(h.wanted))
    const { sync, flow } = await fresh()
    expect((await sync.syncNodesFile(ctx)).skipped).toBe(true)
    expect(calls).toEqual([])
    // Built from it too: nothing for the machines on the bar.
    h.built = { sha256: sha(renderNodesFile(h.wanted)), nodes: [] }
    expect((await flow.nodesChange()).changed).toBe(false)
  })

  it('refuses an Apply when the controller could not commit the table', async () => {
    writes = ['fail']
    const { flow } = await fresh()
    expect(await flow.runApply(ctx, 'santiago')).toMatchObject({ ok: false, code: 'unavailable' })
    expect(applies()).toEqual([])
  })

  it('leaves the legacy writer as it was: the Apply carries nodes.json, nothing is synced', async () => {
    h.writer = 'legacy'
    const { flow } = await fresh()
    await flow.runApply(ctx, 'santiago')
    expect(calls.some((c) => c.m === 'nodes.write_file')).toBe(false)
    expect(filesOf(0)).toContain('nodes.json')
  })
})
