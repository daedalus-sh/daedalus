import { createHash } from 'node:crypto'
import { mkdtemp, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { Ctx } from '../core/ctx'
import { type NodeForFile, renderNodesFile } from '../lib/nodes-file'

// site/nodes.json with the controller as its writer (wave 6.3.3): the table
// goes to the controller, which commits it (the Apply that follows and the
// bar's comparison are the controller's own since 6.5.6). The controller
// here is a fake that "commits" by writing the site dir, as the helper's
// commit would; nodes-file.sh and its lock are tested against real git in
// nix/tests/host-scripts.

const h = vi.hoisted(() => ({
  writer: 'core' as 'legacy' | 'core',
  built: { sha256: null as string | null, nodes: [] as unknown[] },
  wanted: [] as NodeForFile[],
}))

vi.mock('./contract/domains/nodes', () => ({
  nodesExport: async () => ({ writer: h.writer, built: h.built }),
}))
vi.mock('../lib/repo/nodes', () => ({
  nodesForFile: async () => h.wanted,
  fileRows: async () =>
    h.wanted.map((n) => ({ id: n.id, state: 'approved', os: n.os, hostname: n.name, policy: {} })),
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
  return { sync: await import('./nodes-file-sync') }
}

describe('the controller as the writer of nodes.json', () => {
  it('reads the base again when another commit landed', async () => {
    writes = ['stale', 'commit']
    const { sync } = await fresh()
    const r = await sync.syncNodesFile(ctx, 'santiago')
    expect(r.answer?.outcome).toBe('committed')
    expect(calls.filter((c) => c.m === 'nodes.write_file')).toHaveLength(2)
  })

  it('asks nothing when the committed file is already the table', async () => {
    await writeFile(join(site, 'nodes.json'), renderNodesFile(h.wanted))
    const { sync } = await fresh()
    expect((await sync.syncNodesFile(ctx)).skipped).toBe(true)
    expect(calls).toEqual([])
  })
})
