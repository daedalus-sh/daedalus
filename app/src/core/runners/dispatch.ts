import { randomBytes } from 'node:crypto'
import type { NodeRunnersOk } from '../../host/controller/generated'
import {
  type Candidate,
  heldRepos,
  type IdleRunner,
  isLabel,
  judgeRun,
  labelsCover,
  MAX_PARALLEL,
  machineLabels,
  plan,
  type QueuedJob,
  runnerName,
  wantsSelfHosted,
} from '../../lib/runners'
import type { Ctx } from '../ctx'

// GitHub Actions runners on the operator's machines: the pass that turns the
// queue into runners. The GitHub App's `workflow_job` deliveries fill the
// queue (routes/api.github.webhook.ts → ./jobs.ts); each pass
//
//   1. reads what every machine says of its runners (the controller's
//      `nodes.runners`) and settles the rows it started: up, ended, lost;
//   2. stops a runner that has waited `IDLE_MAX_MS` with no job of its
//      repository left for it — a just-in-time runner waits for ever, and
//      holds a slot while it does;
//   3. asks GitHub what started each new job's run: only a push, a manual
//      or scheduled run or a release, from the repository's own code, may
//      have a runner (lib/runners.ts `judgeRun`). While any other job of a
//      repository waits, no runner starts or waits for that repository;
//   4. starts a runner for each queued job that no waiting runner covers
//      and a machine can take (lib/runners.ts `plan`): the host registers it
//      with GitHub (host/runners/github.ts), the machine runs it.
//
// A runner takes one job and is gone, on GitHub's side and the machine's. A
// registration that never ran its job is removed here, so nothing is left
// listed on the repository.
//
// One pass at a time per process: a wake during a pass runs one more after
// it. The slot is on globalThis because Vite re-evaluates this file while the
// process lives on (host/gateway-sync.ts is the pattern).

const TICK_MS = 30_000
const RELEASE_EVERY_MS = 60 * 60_000
/** How long a runner may wait for a job before it is stopped. */
export const IDLE_MAX_MS = 10 * 60_000
/** A machine gets this long to show a runner it was handed before the row is called lost. */
const START_GRACE_MS = 3 * 60_000
/** A machine that left with a runner going is waited for this long. */
const AWAY_MAX_MS = 6 * 60 * 60_000
/** GitHub gives up on a queued job a self-hosted runner never took after a day. */
const QUEUE_MAX_MS = 24 * 60 * 60_000
const HISTORY_MS = 30 * 24 * 60 * 60_000
/** After the host refuses a registration for a repository, it is not asked again this soon. */
const REFUSED_HOLD_MS = 60_000

type Slot = {
  handle: unknown
  running: Promise<void> | null
  again: boolean
  releaseAt: number
  /** Repository → when a refused registration may be tried again. */
  held: Map<string, number>
  /** What the last pass could not do, for the Runners tab. */
  notes: string[]
  at: string | null
}
const SLOT = Symbol.for('daedalus.runners.dispatch.v1')
const g = globalThis as unknown as Record<symbol, Slot | undefined>
function slot(): Slot {
  g[SLOT] ??= {
    handle: null,
    running: null,
    again: false,
    releaseAt: 0,
    held: new Map(),
    notes: [],
    at: null,
  }
  return g[SLOT]
}

/** The last pass: when it ran and what it could not do. */
export function lastPass(): { at: string | null; notes: string[] } {
  const s = slot()
  return { at: s.at, notes: [...s.notes] }
}

/** A pass now (a delivery arrived, a switch moved). Never throws. */
export function wakeRunners(): void {
  const s = slot()
  if (s.running !== null) {
    s.again = true
    return
  }
  s.running = (async () => {
    try {
      const { makeCtx } = await import('../ctx')
      const ctx = await makeCtx()
      do {
        s.again = false
        await pass(ctx, s)
      } while (s.again)
    } catch (e) {
      console.warn(`[runners] pass failed: ${e instanceof Error ? e.message : String(e)}`)
    } finally {
      s.running = null
    }
  })()
}

/** The thirty-second pass, started once per process by host/background.ts. Idempotent. */
export function ensureRunners(): void {
  // Wave 6.3.4: once the controller owns the machines, its own pass runs
  // the runners (agent/src/service/web/runners.rs) and this one never starts.
  if (process.env.DAEDALUS_MACHINES_OWNER === 'rust') return
  const s = slot()
  if (s.handle !== null) return
  const handle = setInterval(wakeRunners, TICK_MS)
  ;(handle as { unref?: () => void }).unref?.()
  s.handle = handle
  wakeRunners()
}

export function stopRunners(): void {
  const s = slot()
  if (s.handle !== null) clearInterval(s.handle as ReturnType<typeof setInterval>)
  s.handle = null
}

/** Ask GitHub what started the run of each queued job not yet judged, once per run. */
async function judgeNew(
  ctx: Ctx,
  repo: typeof import('../../lib/repo/runners'),
  notes: string[],
): Promise<void> {
  const fresh = (await repo.queuedJobs()).filter((j) => j.trusted === null)
  if (fresh.length === 0) return
  const { ghApp, otherInstallations } = await import('../github-app')
  const others = (await otherInstallations(ctx)).data
  const seen = new Set<number>()
  for (const j of fresh) {
    if (seen.has(j.runId)) continue
    seen.add(j.runId)
    const [account = '', name = ''] = j.repo.split('/')
    // The owner's installation, or the read-only one of a trusted account.
    const as =
      account.toLowerCase() === ctx.site.owner.toLowerCase()
        ? null
        : (others.find((i) => i.account?.login.toLowerCase() === account.toLowerCase())
            ?.installationId ?? undefined)
    if (as === undefined) {
      notes.push(`${j.repo} · ${j.name}: the GitHub App has no token for ${account}, so it waits`)
      continue
    }
    const r = await ghApp<{
      event?: unknown
      repository?: { id?: unknown }
      head_repository?: { id?: unknown } | null
    }>(
      ctx,
      `/repos/${encodeURIComponent(account)}/${encodeURIComponent(name)}/actions/runs/${String(j.runId)}`,
      {},
      as,
    )
    const event = r.body?.event
    const repositoryId = r.body?.repository?.id
    if (r.status !== 200 || typeof event !== 'string' || typeof repositoryId !== 'number') {
      notes.push(`${j.repo} · ${j.name}: GitHub did not say what started its run, so it waits`)
      continue
    }
    const head = r.body?.head_repository?.id
    const verdict = judgeRun({
      event,
      repositoryId,
      headRepositoryId: typeof head === 'number' ? head : null,
    })
    await repo.setTrust(j.runId, verdict.trusted, verdict.note)
  }
}

type Machine = {
  id: string
  name: string
  labels: string[]
  doc: NodeRunnersOk | null
}

export async function pass(ctx: Ctx, s: Slot): Promise<void> {
  const { runnersConfigured, registerRunner, removeRunner } = await import(
    '../../host/runners/github'
  )
  if (!runnersConfigured(ctx)) return
  const repo = await import('../../lib/repo/runners')
  const now = Date.now()
  const notes: string[] = []

  if (now >= s.releaseAt) {
    s.releaseAt = now + RELEASE_EVERY_MS
    const { refreshRunnerPins } = await import('../../host/runners/release')
    const moved = await refreshRunnerPins(ctx)
    for (const f of moved.failed) notes.push(`runner release for ${f.id}: ${f.reason}`)
    await repo.dropStaleQueued(new Date(now - QUEUE_MAX_MS))
    await repo.pruneJobs(new Date(now - HISTORY_MS))
    await repo.pruneRunners(new Date(now - HISTORY_MS))
  }

  await judgeNew(ctx, repo, notes)
  const [queuedRows, live] = await Promise.all([repo.queuedJobs(), repo.liveRunners()])
  const held = heldRepos(queuedRows)
  for (const j of queuedRows) {
    if (j.trusted === false) {
      notes.push(`${j.repo} · ${j.name}: no runner, ${j.trustNote ?? 'its run is not trusted'}`)
    }
  }
  for (const r of held) notes.push(`${r}: no runner starts while that job waits`)
  if (queuedRows.length === 0 && live.length === 0) {
    s.notes = notes
    s.at = new Date(now).toISOString()
    return
  }

  // ── the machines ─────────────────────────────────────────────────────────
  const { allNodeRows } = await import('../../lib/repo/nodes')
  const { netNameOf } = await import('../../lib/nodes-file')
  const rows = (await allNodeRows()).filter(
    (n) =>
      n.state === 'approved' && (n.policy.runners === true || live.some((r) => r.nodeId === n.id)),
  )
  const machines = new Map<string, Machine>()
  await Promise.all(
    rows.map(async (n) => {
      const name = netNameOf(n)
      let doc: NodeRunnersOk | null = null
      try {
        doc = await ctx.controller.call('nodes.runners', { id: n.id })
      } catch {
        // The controller could not be asked: the machine is unknown this pass.
      }
      machines.set(n.id, {
        id: n.id,
        name,
        labels:
          n.policy.runners === true ? machineLabels({ os: n.os, arch: n.arch, netName: name }) : [],
        doc,
      })
    }),
  )

  // ── settle what was started ──────────────────────────────────────────────
  const still: typeof live = []
  for (const r of live) {
    const m = machines.get(r.nodeId)
    const age = now - r.createdAt.getTime()
    const end = async (outcome: string): Promise<void> => {
      // Retain the reservation until removal succeeds. GitHub also accepts an already absent runner.
      // A runner that took a job removed itself; one that did not is still
      // listed on the repository.
      if (r.jobId === null) {
        const gone = await removeRunner(ctx, { repo: r.repo, githubId: r.githubId })
        if (!gone.ok) {
          notes.push(`${r.name} is still registered on ${r.repo}: ${gone.reason}`)
          still.push(r)
          return
        }
      }
      await repo.markEnded(r.name, outcome)
    }
    if (m === undefined) {
      await end('the machine is no longer approved')
      continue
    }
    const doc = m.doc?.runners ?? null
    if (m.doc === null || !m.doc.connected || doc === null) {
      if (age > AWAY_MAX_MS) await end('the machine did not come back')
      else still.push(r)
      continue
    }
    const run = doc.runs.find((x) => x.name === r.name)
    if (run === undefined) {
      const received = Date.parse(m.doc.received_at ?? '')
      // A cached report that predates delivery cannot disprove a start.
      if (received <= now && received > r.createdAt.getTime() + START_GRACE_MS)
        await end('the machine has no record of it')
      else if (age > AWAY_MAX_MS) await end('the machine did not report back')
      else still.push(r)
      continue
    }
    if (run.phase === 'finished' || run.phase === 'failed' || run.phase === 'stopped') {
      await end(run.message === '' ? run.phase : run.message)
      continue
    }
    if (run.phase === 'running' && r.state === 'starting') await repo.markUp(r.name)
    still.push(r)
  }

  const queue: QueuedJob[] = queuedRows
    .filter(
      (j) =>
        !held.has(j.repo.toLowerCase()) &&
        !still.some((r) => r.jobId === j.id) &&
        wantsSelfHosted(j.labels) &&
        j.labels.every(isLabel),
    )
    .map((j) => ({ id: j.id, repo: j.repo, labels: j.labels }))

  // ── stop what waits for nothing ──────────────────────────────────────────
  const waiting: typeof live = []
  for (const r of still) {
    if (r.jobId !== null) continue
    const wanted = queue.some(
      (j) => j.repo.toLowerCase() === r.repo.toLowerCase() && labelsCover(r.labels, j.labels),
    )
    // A waiting runner of a held repository would take the job it is held for.
    if (held.has(r.repo.toLowerCase()) || (!wanted && now - r.createdAt.getTime() > IDLE_MAX_MS)) {
      try {
        await ctx.controller.call('nodes.runner_stop', { id: r.nodeId, name: r.name })
      } catch (e) {
        notes.push(`${r.name} could not be stopped: ${e instanceof Error ? e.message : String(e)}`)
      }
      // The machine's next document says `stopped`, and the next pass ends the row.
      continue
    }
    waiting.push(r)
  }

  // ── start what the queue needs ───────────────────────────────────────────
  const idle: IdleRunner[] = waiting.map((r) => ({ name: r.name, repo: r.repo, labels: r.labels }))
  const candidates: Candidate[] = []
  for (const m of machines.values()) {
    const doc = m.doc?.runners ?? null
    if (m.labels.length === 0 || m.doc === null || !m.doc.connected || doc === null) continue
    if (!doc.enabled) continue
    if (doc.blocked !== null) {
      if (queue.some((j) => labelsCover(m.labels, j.labels)))
        notes.push(`${m.name}: ${doc.blocked}`)
      continue
    }
    const going = still.filter((r) => r.nodeId === m.id).length
    candidates.push({
      nodeId: m.id,
      labels: m.labels,
      free: Math.max(0, Math.min(MAX_PARALLEL, doc.slots) - going),
    })
  }

  const ready = queue.filter((j) => (s.held.get(j.repo.toLowerCase()) ?? 0) <= now)
  for (const a of plan(ready, idle, candidates)) {
    if ((s.held.get(a.repo.toLowerCase()) ?? 0) > now) continue
    const m = machines.get(a.nodeId)
    if (m === undefined) continue
    const name = runnerName(m.name, randomBytes(4).toString('hex'))
    const run = queuedRows.find((j) => j.id === a.jobId)?.runId
    if (run === undefined) continue
    const reg = await registerRunner(ctx, { repo: a.repo, run, name, labels: a.labels })
    if (!reg.ok) {
      s.held.set(a.repo.toLowerCase(), now + REFUSED_HOLD_MS)
      notes.push(`${a.repo}: ${reg.reason}`)
      continue
    }
    await repo.insertRunner({
      name,
      nodeId: a.nodeId,
      repo: a.repo,
      labels: a.labels,
      githubId: reg.value.githubId,
      version: m.doc?.runners?.version ?? null,
    })
    try {
      await ctx.controller.call('nodes.runner_start', {
        id: a.nodeId,
        name,
        repo: a.repo,
        jitconfig: reg.value.jitconfig,
      })
    } catch {
      // The machine may already be running. Keep the durable starting row,
      // never replay the credential and reconcile against the next report.
      notes.push(`${m.name} did not confirm ${name}. Waiting for its report.`)
    }
  }

  for (const j of queue) {
    const anyone = [...machines.values()].some((m) => labelsCover(m.labels, j.labels))
    if (!anyone)
      notes.push(`${j.repo} job ${String(j.id)}: no machine carries ${j.labels.join(', ')}`)
  }
  s.notes = [...new Set(notes)].slice(0, 20)
  s.at = new Date(now).toISOString()
}
