import { controllerRows } from '../../host/machines-rows'
import { runnerJobs, runners } from '../../host/machines-shapes'
import type { RunnerJobStatus } from '../../host/schema'

// The runners' rows: the controller's since wave 6.3.4, its runner pass
// (agent/src/service/web/runners.rs) fills and settles them, and since 6.3.6
// the app's tables are gone. These are the reads the Actions page makes,
// from its registry (host/machines-rows.ts), filtered and ordered as the
// SQL was.

export type RunnerJobRow = typeof runnerJobs.$inferSelect
export type RunnerRow = typeof runners.$inferSelect

const jobsThere = (): Promise<RunnerJobRow[]> => controllerRows('runner_jobs', runnerJobs)
const runnersThere = (): Promise<RunnerRow[]> => controllerRows('runners', runners)
const time = (d: Date): number => d.getTime()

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

/** The queue, oldest first. */
export async function queuedJobs(): Promise<RunnerJobRow[]> {
  return (await jobsThere())
    .filter((j) => j.status === 'queued')
    .sort((a, b) => time(a.queuedAt) - time(b.queuedAt) || a.id - b.id)
}

export async function jobsSince(since: Date): Promise<RunnerJobRow[]> {
  return (await jobsThere()).filter((j) => time(j.queuedAt) >= time(since))
}

export async function recentRunners(limit: number): Promise<RunnerRow[]> {
  return (await runnersThere())
    .sort((a, b) => time(b.createdAt) - time(a.createdAt))
    .slice(0, limit)
}
