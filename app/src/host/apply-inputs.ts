import { readFile } from 'node:fs/promises'
import { join } from 'node:path'
import { env } from './env'

// What the controller plans an Apply from that this app still owns
// (Daedalus 1.0 wave 6.5.4, `fleet.daedalus.applyOwner = "rust"`): one read,
// `GET /api/controller/apply-inputs`, asked only by the controller on its own
// socket (core/bridge.ts `openControllerRequest`; the controller's web door
// answers every outside `/api/controller/*` with 404). The controller decodes
// it strictly (agent controller/api/apply.rs `Fetched`).
//
// The registry is the controller's own (6.8.6): it renders the rows and
// apps.json from its ledger, so this answer carries neither. The rest is what
// `currentChanges` reads beside the site document: the manifest, the moved
// secrets, the machines' rows and the nodes export; then the status file as
// the host wrote it, the stamp's facts and the running document (for a box
// with no committed site.json). The commit switch is the controller's own
// (its store's preference), so it is not here. Never the draft or
// site.json: the controller reads those itself. Nothing secret: the rows
// carry environment variables' names and values exactly as apps.json does.

export type ApplyInputs = {
  version: 2
  records: null
  registry: ''
  manifest: unknown[]
  moved: string[]
  rows: unknown[]
  nodes: { writer: 'legacy' | 'core'; built: { sha256: string | null; nodes: unknown } }
  status: {
    id: string | null
    state: string
    phase: string
    operation: string | null
    commit: string | null
  }
  facts: unknown
  site: unknown
}

/** The status file as the host wrote it, without the app's reading of it. */
async function rawStatus(): Promise<ApplyInputs['status']> {
  const idle = { id: null, state: 'idle', phase: '', operation: null, commit: null }
  let raw: unknown
  try {
    raw = JSON.parse(
      await readFile(join(env.get('VERBS_DIR') ?? '/verbs', 'apply-status.json'), 'utf8'),
    )
  } catch {
    return idle
  }
  if (raw === null || typeof raw !== 'object' || Array.isArray(raw)) return idle
  const r = raw as Record<string, unknown>
  const text = (v: unknown) => (typeof v === 'string' && v !== '' ? v : null)
  return {
    id: text(r.id),
    state: typeof r.state === 'string' ? r.state : 'idle',
    phase: typeof r.phase === 'string' ? r.phase : '',
    operation: text(r.operation),
    commit: text(r.commit),
  }
}

export async function applyInputs(): Promise<ApplyInputs> {
  const { registryFormat } = await import('./site-registry')
  const { manifestEntries } = await import('./nix-manifest')
  const { secretChanges } = await import('./secret-changes')
  const { nodesForFile } = await import('../lib/repo/nodes')
  const { nodesExport } = await import('./contract/domains/nodes')
  const { makeCtx } = await import('../core/ctx')
  const { runningSite, siteStampFacts } = await import('../core/site')

  const { managed } = await registryFormat()
  if (!managed) throw new Error('Rust deployment requires a managed registry')
  const [manifest, moved, rows, exported, status, facts, site] = await Promise.all([
    manifestEntries(),
    secretChanges(),
    nodesForFile(),
    nodesExport(),
    rawStatus(),
    siteStampFacts(),
    makeCtx().then(runningSite),
  ])
  return {
    version: 2,
    records: null,
    registry: '',
    // One entry a name, as the comparison sends them.
    manifest: [...new Map(manifest.map((m) => [m.name, m])).values()],
    moved: [...moved],
    rows,
    nodes: {
      writer: exported.writer,
      built: { sha256: exported.built.sha256, nodes: exported.built.nodes },
    },
    status,
    facts,
    site,
  }
}
