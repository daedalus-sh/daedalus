import {
  arrayOf,
  bool,
  type Decoder,
  decode,
  nullable,
  num,
  obj,
  optional,
  str,
} from '../../lib/contract/decode'
import type { JobDelivery } from '../../lib/repo/runners'
import { wantsSelfHosted } from '../../lib/runners'

// A `workflow_job` delivery from the GitHub App, read into the queue's row
// (lib/repo/runners.ts). Only a job that asks for a self-hosted runner is
// kept: GitHub's own runners are not this box's business.

type WorkflowJobEvent = {
  action: string
  workflow_job: {
    id: number
    run_id: number
    name: string
    workflow_name: string | null
    labels: string[]
    status: string
    conclusion: string | null
    runner_name: string | null
    html_url: string | null
    created_at: string
    started_at: string | null
    completed_at: string | null
  }
  repository: { name: string; private: boolean; owner: { id: number } }
}

const event: Decoder<WorkflowJobEvent> = obj({
  action: str,
  workflow_job: obj({
    id: num,
    run_id: num,
    name: str,
    workflow_name: optional(nullable(str), null),
    labels: arrayOf(str),
    status: str,
    conclusion: optional(nullable(str), null),
    runner_name: optional(nullable(str), null),
    html_url: optional(nullable(str), null),
    created_at: str,
    started_at: optional(nullable(str), null),
    completed_at: optional(nullable(str), null),
  }),
  repository: obj({ name: str, private: bool, owner: obj({ id: num }) }),
})

const when = (s: string | null): Date | null => {
  if (s === null) return null
  const d = new Date(s)
  return Number.isNaN(d.getTime()) ? null : d
}

export type JobReading =
  | { kind: 'job'; job: JobDelivery }
  | {
      kind: 'ignore'
      reason: 'bad-payload' | 'owner-mismatch' | 'public-repository' | 'not-self-hosted' | 'waiting'
    }

/**
 * What a delivery says of a job. `ownerId` is the App's owner (site.json): a
 * delivery about another account's repository is not one this box registers
 * runners for, whoever signed it. Nor is a public repository's: anyone may
 * open a pull request there, and a job runs as the operator.
 */
export function readJob(payload: unknown, ownerId: number): JobReading {
  let e: WorkflowJobEvent
  try {
    e = decode(event, payload)
  } catch {
    return { kind: 'ignore', reason: 'bad-payload' }
  }
  if (e.repository.owner.id !== ownerId) return { kind: 'ignore', reason: 'owner-mismatch' }
  if (!e.repository.private) return { kind: 'ignore', reason: 'public-repository' }
  const j = e.workflow_job
  if (!wantsSelfHosted(j.labels)) return { kind: 'ignore', reason: 'not-self-hosted' }
  // `waiting` is a job held by an environment's protection rule: it asks for
  // a runner only once it is `queued`.
  const status =
    j.status === 'queued' || j.status === 'in_progress' || j.status === 'completed'
      ? j.status
      : null
  const queuedAt = when(j.created_at)
  if (status === null || queuedAt === null) return { kind: 'ignore', reason: 'waiting' }
  return {
    kind: 'job',
    job: {
      id: j.id,
      repo: e.repository.name,
      runId: j.run_id,
      name: j.name.slice(0, 200),
      workflow: j.workflow_name?.slice(0, 200) ?? null,
      labels: j.labels.slice(0, 16).map((l) => l.slice(0, 64)),
      status,
      conclusion: j.conclusion,
      runnerName: j.runner_name?.slice(0, 64) ?? null,
      htmlUrl: j.html_url?.startsWith('https://github.com/') === true ? j.html_url : null,
      queuedAt,
      startedAt: when(j.started_at),
      completedAt: when(j.completed_at),
    },
  }
}

/** Record a job and wake the dispatcher; the runner that took it is named on its row. */
export async function recordJob(job: JobDelivery): Promise<void> {
  const repo = await import('../../lib/repo/runners')
  await repo.putJob(job)
  if (job.runnerName !== null && job.status !== 'queued') {
    await repo.assignJob(job.runnerName, job.id)
  }
  const { wakeRunners } = await import('./dispatch')
  wakeRunners()
}
