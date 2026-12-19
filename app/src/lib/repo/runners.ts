import { and, asc, desc, eq, gte, inArray, isNull, lt, ne, sql } from 'drizzle-orm'
import { db } from '../../host/db'
import { machinesAtController } from '../../host/machines-door'
import { controllerRows } from '../../host/machines-rows'
import { type RunnerJobStatus, runnerJobs, runners } from '../../host/schema'

// The runners tables' rows (host/schema.ts says what each keeps;
// core/runners/ decides what goes in and when).

export type RunnerJobRow = typeof runnerJobs.$inferSelect
export type RunnerRow = typeof runners.$inferSelect

// Once the controller owns the machines, the reads below come from its
// registry (host/machines-rows.ts, wave 6.3.5): the tables here are its
// copy, which may stand still. They are filtered and ordered as the SQL was.
const atController = machinesAtController
const jobsThere = (): Promise<RunnerJobRow[]> => controllerRows('runner_jobs', runnerJobs)
const runnersThere = (): Promise<RunnerRow[]> => controllerRows('runners', runners)
const time = (d: Date): number => d.getTime()

/** How far a job has come: a delivery that arrives late never moves one back. */
const RANK: Record<RunnerJobStatus, number> = { queued: 0, in_progress: 1, completed: 2 }

export type JobDelivery = {
  id: number
  repo: string
  runId: number
  name: string
  workflow: string | null
  labels: string[]
  status: RunnerJobStatus
  conclusion: string | null
  runnerName: string | null
  htmlUrl: string | null
  queuedAt: Date
  startedAt: Date | null
  completedAt: Date | null
}

/**
 * Record what a `workflow_job` delivery says. GitHub does not order
 * deliveries, so a row only moves forward: a `queued` arriving after its
 * `in_progress` changes nothing.
 */
export async function putJob(j: JobDelivery): Promise<void> {
  const forward = sql`(CASE ${runnerJobs.status} WHEN 'queued' THEN 0 WHEN 'in_progress' THEN 1 ELSE 2 END) <= ${RANK[j.status]}`
  await db
    .insert(runnerJobs)
    .values(j)
    .onConflictDoUpdate({
      target: runnerJobs.id,
      set: {
        status: j.status,
        conclusion: j.conclusion,
        runnerName: j.runnerName,
        htmlUrl: j.htmlUrl,
        startedAt: j.startedAt,
        completedAt: j.completedAt,
        updatedAt: new Date(),
      },
      setWhere: forward,
    })
}

/** Record what GitHub said started a job's run. */
export async function setTrust(
  runId: number,
  trusted: boolean,
  note: string | null,
): Promise<void> {
  await db.update(runnerJobs).set({ trusted, trustNote: note }).where(eq(runnerJobs.runId, runId))
}

/** The queue, oldest first. */
export async function queuedJobs(): Promise<RunnerJobRow[]> {
  if (atController()) {
    return (await jobsThere())
      .filter((j) => j.status === 'queued')
      .sort((a, b) => time(a.queuedAt) - time(b.queuedAt) || a.id - b.id)
  }
  return db
    .select()
    .from(runnerJobs)
    .where(eq(runnerJobs.status, 'queued'))
    .orderBy(asc(runnerJobs.queuedAt), asc(runnerJobs.id))
}

/** A queued job nothing has said a word about since `before` is not waiting any more. */
export async function dropStaleQueued(before: Date): Promise<number> {
  const gone = await db
    .delete(runnerJobs)
    .where(and(eq(runnerJobs.status, 'queued'), lt(runnerJobs.queuedAt, before)))
    .returning({ id: runnerJobs.id })
  return gone.length
}

export async function recentJobs(limit: number): Promise<RunnerJobRow[]> {
  if (atController()) {
    return (await jobsThere()).sort((a, b) => time(b.queuedAt) - time(a.queuedAt)).slice(0, limit)
  }
  return db.select().from(runnerJobs).orderBy(desc(runnerJobs.queuedAt)).limit(limit)
}

export async function jobsSince(since: Date): Promise<RunnerJobRow[]> {
  if (atController()) return (await jobsThere()).filter((j) => time(j.queuedAt) >= time(since))
  return db.select().from(runnerJobs).where(gte(runnerJobs.queuedAt, since))
}

export async function pruneJobs(before: Date): Promise<void> {
  await db
    .delete(runnerJobs)
    .where(and(ne(runnerJobs.status, 'queued'), lt(runnerJobs.queuedAt, before)))
}

export async function insertRunner(
  r: Pick<RunnerRow, 'name' | 'nodeId' | 'repo' | 'labels' | 'githubId' | 'version'>,
): Promise<void> {
  await db.insert(runners).values({ ...r, state: 'starting' })
}

/** The runners not yet ended, oldest first. */
export async function liveRunners(): Promise<RunnerRow[]> {
  if (atController()) {
    return (await runnersThere())
      .filter((r) => r.state === 'starting' || r.state === 'up')
      .sort((a, b) => time(a.createdAt) - time(b.createdAt))
  }
  return db
    .select()
    .from(runners)
    .where(inArray(runners.state, ['starting', 'up']))
    .orderBy(asc(runners.createdAt))
}

export async function recentRunners(limit: number): Promise<RunnerRow[]> {
  if (atController()) {
    return (await runnersThere())
      .sort((a, b) => time(b.createdAt) - time(a.createdAt))
      .slice(0, limit)
  }
  return db.select().from(runners).orderBy(desc(runners.createdAt)).limit(limit)
}

export async function markUp(name: string): Promise<void> {
  await db
    .update(runners)
    .set({ state: 'up' })
    .where(and(eq(runners.name, name), eq(runners.state, 'starting')))
}

/** End a runner's row once; true when this call ended it. */
export async function markEnded(name: string, outcome: string): Promise<boolean> {
  const ended = await db
    .update(runners)
    .set({ state: 'ended', outcome, endedAt: new Date() })
    .where(and(eq(runners.name, name), ne(runners.state, 'ended')))
    .returning({ name: runners.name })
  return ended.length > 0
}

/** The job a runner took, as that job's `in_progress` delivery names it. */
export async function assignJob(name: string, jobId: number): Promise<void> {
  await db
    .update(runners)
    .set({ jobId })
    .where(and(eq(runners.name, name), isNull(runners.jobId)))
}

export async function pruneRunners(before: Date): Promise<void> {
  await db.delete(runners).where(and(eq(runners.state, 'ended'), lt(runners.createdAt, before)))
}
