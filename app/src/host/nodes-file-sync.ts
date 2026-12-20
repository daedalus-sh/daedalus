import { createHash } from 'node:crypto'
import { readFile } from 'node:fs/promises'
import { join } from 'node:path'
import type { Ctx } from '../core/ctx'
import type { NodesFileWritten } from './controller/generated/NodesFileWritten'
import type { NodesTableRow } from './controller/generated/NodesTableRow'

// site/nodes.json with the controller as its writer (fleet.daedalus.nodesWriter
// = "core", Daedalus 1.0 wave 6.3.3; host/contract/domains/nodes.ts).
//
// The nodes table stays the decision source. After every change to it the
// app hands the controller the whole table (`nodes.write_file`); the
// controller renders the file with the same resolution as `nodesForFile`
// (controller-core `nodes_file`) and the root helper commits that one path
// under the rebuild lock (nix/stacks/daedalus/host/nodes-file.sh). Nothing is
// rebuilt: the next Apply does, because the file moved since the running
// generation (host/apply-flow.ts `nodesChange`).
//
// The order is the protocol: `base`, the sha256 of the committed file, is
// read BEFORE the rows. Under the lock the helper checks HEAD's file is still
// that one; if another writer committed in between the answer is `stale`, and
// this reads both again. A change made after the rows were read is its own
// sync, queued behind this one, so the last commit always holds the last rows.

export type NodesFileSync = {
  at: string
  answer: NodesFileWritten | null
  /** Ours, for no answer: the controller was unreachable or refused the call. */
  error: string | null
  /** The table already rendered to the committed bytes: nothing was asked. */
  skipped: boolean
}

type Slot = {
  tail: Promise<unknown>
  queued: Promise<NodesFileSync> | null
  last: NodesFileSync | null
}
const SLOT = Symbol.for('daedalus.nodes-file.sync')
function slot(): Slot {
  const g = globalThis as unknown as Record<symbol, Slot | undefined>
  let s = g[SLOT]
  if (s === undefined) {
    s = { tail: Promise.resolve(), queued: null, last: null }
    g[SLOT] = s
  }
  return s
}

/** Tries per sync: each `stale` means another commit landed, and is read again. */
const ATTEMPTS = 3
/** The helper may wait on the rebuild lock (an Apply's build) before it answers. */
const WAIT_MS = 120_000

/** The committed file's bytes and the base they make, or null when they cannot be read. */
export async function committedNodesFile(): Promise<{ text: string | null; base: string } | null> {
  const { env } = await import('./env')
  try {
    const text = await readFile(join(env.get('SITE_PATH'), 'nodes.json'), 'utf8')
    return { text, base: createHash('sha256').update(text, 'utf8').digest('hex') }
  } catch (error) {
    if (error instanceof Error && 'code' in error && error.code === 'ENOENT') {
      return { text: null, base: 'absent' }
    }
    return null
  }
}

async function attempt(
  ctx: Pick<Ctx, 'controller'>,
  actor: string,
): Promise<{ answer: NodesFileWritten | null; skipped: boolean }> {
  const committed = await committedNodesFile()
  if (committed === null) throw new Error('site/nodes.json cannot be read')
  // The rows AFTER the base: see the header.
  const { fileRows, nodesForFile } = await import('../lib/repo/nodes')
  const { bindingsOfNodesFile, renderNodesFile } = await import('../lib/nodes-file')
  const rows: NodesTableRow[] = (await fileRows()).map((r) => ({
    id: r.id,
    state: r.state,
    os: r.os,
    hostname: r.hostname,
    policy: r.policy as Record<string, unknown> | null,
  }))
  const wanted = await nodesForFile()
  // The bindings ride along as committed: the controller carries them too.
  const text = renderNodesFile(wanted, bindingsOfNodesFile(committed.text))
  if (committed.text === text || (committed.text === null && wanted.length === 0)) {
    return { answer: null, skipped: true }
  }
  const answer = await ctx.controller.call(
    'nodes.write_file',
    { rows, base: committed.base, actor },
    { waitMs: WAIT_MS },
  )
  return { answer, skipped: false }
}

async function run(ctx: Pick<Ctx, 'controller'>, actor: string): Promise<NodesFileSync> {
  const at = new Date().toISOString()
  let result: NodesFileSync = { at, answer: null, error: null, skipped: false }
  try {
    for (let i = 0; i < ATTEMPTS; i++) {
      const { answer, skipped } = await attempt(ctx, actor)
      result = { at, answer, error: null, skipped }
      if (answer?.outcome !== 'stale') break
    }
  } catch (e) {
    result = { at, answer: null, error: e instanceof Error ? e.message : String(e), skipped: false }
  }
  slot().last = result
  const a = result.answer
  if (a !== null) {
    console.info(
      `nodes-file: ${a.outcome}${a.commit === null ? '' : ` ${a.commit}`}${
        a.fields.length > 0 ? ` (${a.fields.join(', ')})` : ''
      }${a.outcome === 'committed' || a.outcome === 'unchanged' ? '' : `: ${a.detail}`}`,
    )
    // Flagged, never written: a binding is recorded by placement.assign
    // alone, so a conflict between two machines' claims stays the
    // operator's to settle in Settings › Features.
    for (const c of a.conflicts) {
      console.warn(
        `nodes-file: alias ${c.alias} is claimed by ${c.claims
          .map((x) => `${x.node}/${x.kind}/${x.model}`)
          .join(', ')}`,
      )
    }
  } else if (result.error !== null) {
    console.warn(`nodes-file: not written: ${result.error}`)
  }
  return result
}

/**
 * Commit site/nodes.json from the table now, with the controller as its
 * writer. Never throws. Calls made while one is queued share it; one made
 * while a sync runs queues the next, which reads the table afresh.
 */
export function syncNodesFile(
  ctx: Pick<Ctx, 'controller'>,
  actor = 'daedalus',
): Promise<NodesFileSync> {
  const s = slot()
  if (s.queued !== null) return s.queued
  const q = s.tail.then(() => {
    s.queued = null
    return run(ctx, actor)
  })
  s.queued = q
  s.tail = q.catch(() => undefined)
  return q
}

/**
 * A sync, not awaited, and only when the controller is the writer: for every
 * change to the nodes table (host/controller/nodes.ts runs it after each
 * desired-set sync, core/nodes.ts when a machine's name or OS moved).
 */
export function requestNodesFileSync(ctx: Pick<Ctx, 'controller'>): void {
  void (async () => {
    const { nodesExport } = await import('./contract/domains/nodes')
    if ((await nodesExport()).writer !== 'core') return
    await syncNodesFile(ctx)
  })().catch((e: unknown) => {
    console.warn(`nodes-file: no sync: ${e instanceof Error ? e.message : String(e)}`)
  })
}

export function lastNodesFileSync(): NodesFileSync | null {
  return slot().last
}
