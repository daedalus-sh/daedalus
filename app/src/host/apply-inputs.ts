import { readFile } from 'node:fs/promises'
import { join } from 'node:path'
import { deployWriter } from '../lib/repo/deploy-gate'
import { env } from './env'

// What the controller plans an Apply from that this app still owns
// (Daedalus 1.0 wave 6.5.4, `fleet.daedalus.applyOwner = "rust"`): one read,
// `GET /api/controller/apply-inputs`, asked only by the controller on its own
// socket (core/bridge.ts `openControllerRequest`; the controller's web door
// answers every outside `/api/controller/*` with 404). The controller decodes
// it strictly (agent controller/api/apply.rs `Fetched`).
//
// The registry stays this app's until 6.8: its rows, projected as the
// comparison projects them (host/apply-comparison.ts `project`), and apps.json
// as this app renders them, which the controller plans with only when it is
// the same bytes controller-core renders from the rows. The rest is what
// `currentChanges` reads beside the site document: the manifest, the moved
// secrets, the machines' rows and the nodes export; then the status file as
// the host wrote it, the commit switch, the stamp's facts and the running
// document (for a box with no committed site.json). Never the draft or
// site.json: the controller reads those itself. Nothing secret: the rows
// carry environment variables' names and values exactly as apps.json does.

export type ApplyInputs = {
  version: 1 | 2 | 3
  records: ReturnType<typeof import('./apply-comparison').project>[] | null
  registry: string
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
  commit: boolean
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

const legacyInputs = deployWriter('apply-inputs', () => applyInputsActive(false))

export function applyInputs() {
  return env.get('DAEDALUS_DEPLOY_GENERATION') === 'rust' ? applyInputsActive(true) : legacyInputs()
}

async function applyInputsActive(owned: boolean): Promise<ApplyInputs> {
  const { listApps } = await import('../lib/repo/apps')
  const { registryFormat } = await import('./site-registry')
  const { renderExport, exportRegistry } = await import('../lib/apps/desired')
  const { manifestEntries } = await import('./nix-manifest')
  const { projectRegistry } = await import('./apply-comparison')
  const { secretChanges, commitSwitch } = await import('./apply-flow')
  const { nodesForFile } = await import('../lib/repo/nodes')
  const { nodesExport } = await import('./contract/domains/nodes')
  const { makeCtx } = await import('../core/ctx')
  const { runningSite, siteStampFacts } = await import('../core/site')

  const records = owned ? null : await listApps()
  const { managed, policy } = await registryFormat()
  if (owned && !managed) throw new Error('Rust deployment requires a managed registry')
  const [manifest, moved, rows, exported, status, commit, facts, site] = await Promise.all([
    manifestEntries(),
    secretChanges(),
    nodesForFile(),
    nodesExport(),
    rawStatus(),
    commitSwitch(),
    siteStampFacts(),
    makeCtx().then(runningSite),
  ])
  return {
    // A legacy controller which cannot take a durable claim must fail closed.
    version: owned ? 2 : env.get('DAEDALUS_DEPLOY_GENERATION') === undefined ? 1 : 3,
    records: records === null ? null : projectRegistry(records, managed, policy),
    registry:
      records === null ? '' : renderExport(exportRegistry(records, managed, policy), managed),
    // One entry a name, as the comparison sends them.
    manifest: [...new Map(manifest.map((m) => [m.name, m])).values()],
    moved: [...moved],
    rows,
    nodes: {
      writer: exported.writer,
      built: { sha256: exported.built.sha256, nodes: exported.built.nodes },
    },
    status,
    commit,
    facts,
    site,
  }
}
