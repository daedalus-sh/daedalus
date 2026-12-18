import type { Ctx } from '../core/ctx'
import type { SiteEdit } from '../core/site'
import { buildOf, managedRegistry, type PublicClientSettings } from '../lib/apps/desired'
import type { NodeForFile } from '../lib/nodes-file'
import type { AppRecord } from '../lib/repo/apps'
import type { ApplyComparison } from './controller/generated'
import { MAX_LINE } from './controller/generated/constants'
import type { ManifestEntry } from './nix-manifest'
import { publicClientSettings } from './site-registry'

// Private, passive comparison over the existing controller socket. No new
// file reads or draft lookup. Only currentChanges' inputs are compared.
export type MachineSnapshot = {
  rows: NodeForFile[]
  nodes: 'missing' | 'unreadable' | { read: string }
  /**
   * With the controller as the writer of nodes.json (wave 6.3.3): the file the
   * running generation was built from, as the `nodes` export holds it, which
   * is what the bar measures the machines from. Absent: the Apply writes it.
   */
  core?: { sha256: string | null; nodes: unknown }
}
type Input = {
  site: SiteEdit
  records: AppRecord[]
  manifest: Map<string, ManifestEntry>
  secretsMoved: Set<string>
  machines: MachineSnapshot
  /** `modules.json` as committed (core/site/module-settings.ts), for the roster wording. */
  modules: unknown
  changed: { name: string; fields: string[] }[]
  /** The draft's network.json edit and the committed file (core/site/network-edit.ts). */
  network: { file: import('../core/site/network-file').Committed; edit: unknown }
}
export type Candidate = {
  files: {
    'README.md': string
    'daedalus.json': string
    'apps.json': string
    'nodes.json'?: string
    'site.json'?: string
    'network.json'?: string
  }
  summary: string
}
type Source = 'bar' | 'preview' | 'apply'
type Outcome = ApplyComparison | 'occupied' | 'oversized' | 'unavailable'
const pending = new Set<Source>()
const observed = new Map<string, number>()

function record(source: Source, outcome: Outcome) {
  // One sample per category per minute on frequently polled previews.
  // No exception text, names, payloads, actors or hashes in diagnostics.
  const key = `${source} ${outcome}`
  const now = Date.now()
  if (source !== 'apply' && now - (observed.get(key) ?? 0) < 60_000) return
  observed.set(key, now)
  console.info(`apply.compare ${key}`)
}

export function project(r: AppRecord) {
  // Never forward the database row itself or nested storage metadata.
  return {
    name: r.name,
    managedInNix: r.managedInNix,
    awaitingImage: r.awaitingImage,
    stage: r.stage,
    sourceMode: r.sourceMode,
    deployEnable: r.deployEnable,
    image: r.image,
    hostname: r.hostname,
    postgres: r.postgres,
    objectStorage: r.objectStorage,
    litellm: r.litellm,
    prometheus: r.prometheus,
    mail: r.mail,
    authMode: r.authMode,
    authHealthPath: r.authHealthPath,
    authIsolated: r.authIsolated,
    authAllowedGroups: r.authAllowedGroups,
    authBypassRule: r.authBypassRule,
    egressContainer: r.egressContainer,
    egressHostPort: r.egressHostPort,
    limitCpus: r.limitCpus,
    limitMemoryMb: r.limitMemoryMb,
    limitPids: r.limitPids,
    description: r.description,
    envVars: r.envVars.map(({ key, value, note }) => ({ key, value, note })),
    tasks: r.tasks.map(({ taskId, schedule, command, timeoutSec }) => ({
      taskId,
      schedule,
      command,
      timeoutSec,
    })),
    notes: Object.entries(r.notes),
  }
}

export function projectRegistry(
  records: AppRecord[],
  managed: boolean,
  policy: PublicClientSettings,
) {
  return records.map((row) =>
    managed ? { ...project(row), build: buildOf(row, policy) } : project(row),
  )
}

export function compareApply(
  { controller }: Pick<Ctx, 'controller'>,
  source: Source,
  input: Input,
  running: string | null,
  blocked: string | null,
  candidate?: Candidate,
): void {
  // No queue, retries, or coupling to a slow comparison. A busy bar
  // cannot consume the single slot reserved for the actual Apply.
  if (pending.has(source)) {
    record(source, 'occupied')
    return
  }
  pending.add(source)
  void (async () => {
    try {
      if (
        candidate &&
        Object.keys(candidate.files).some(
          (key) =>
            ![
              'apps.json',
              'nodes.json',
              'site.json',
              'network.json',
              'README.md',
              'daedalus.json',
            ].includes(key),
        )
      )
        return record(source, 'invalid')
      const policy = candidate ? await publicClientSettings() : {}
      const snapshot = JSON.stringify({
        before: input.site.committed,
        desired: input.site.desired,
        records: projectRegistry(
          input.records,
          candidate ? managedRegistry(candidate.files['apps.json'], policy) : false,
          policy,
        ),
        manifest: [...input.manifest.values()],
        moved: [...input.secretsMoved],
        rows: input.machines.rows,
        nodes: input.machines.nodes,
        running,
        expected: { changed: input.changed, site: input.site.changes, blocked },
        candidate: candidate && {
          summary: candidate.summary,
          files: JSON.stringify(candidate.files),
        },
        core: input.machines.core ?? null,
        modules: input.modules,
        network: {
          file:
            input.network.file.kind === 'read'
              ? { read: input.network.file.text }
              : input.network.file.kind,
          edit: input.network.edit,
        },
      })
      // The API escapes the inner JSON again. Never tear down the shared
      // connection by sending a line too large for the controller.
      if (
        Buffer.byteLength(snapshot) > 512 * 1024 ||
        Buffer.byteLength(JSON.stringify(snapshot)) + 128 > MAX_LINE
      )
        return record(source, 'oversized')
      const result = await controller.call('apply.compare', { snapshot }, { waitMs: 1000 })
      record(source, result)
    } catch {
      record(source, 'unavailable')
    } finally {
      pending.delete(source)
    }
  })()
}
