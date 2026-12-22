import type { Access, AnonBudget, RepoKind } from './github'
import type { DayBucket } from './parse'

export type RunRow = {
  id: number
  repo: string
  repoKind: RepoKind
  workflow: string
  branch: string | null
  event: string
  status: string
  conclusion: string | null
  actor: string | null
  sha7: string
  /** Seconds, so far or in total. */
  seconds: number | null
  createdAt: string
  url: string
  /** Where the jobs ran: hosted images by OS, or self-hosted. Empty when unread. */
  ranOn: string[]
  /** The job and step that failed, for a failed run. */
  failed: {
    job: string
    step: string | null
    url: string
  } | null
}

type RepoRunsSummary = {
  repo: string
  kind: RepoKind
  url: string
  access: Access
  runs: number
  failed: number
  /** GitHub's own count for the window; above `runs` when the page did not hold it all. */
  total: number
  p50: number | null
}

export type RunsData = {
  windowDays: number
  totals: {
    runs: number
    ok: number
    failed: number
    cancelled: number
    running: number
    queued: number
    p50: number | null
    p95: number | null
    /** Repositories the box could read runs for, over those it watches. */
    readable: number
    watched: number
  }
  running: RunRow[]
  recent: RunRow[]
  failures: RunRow[]
  days: DayBucket[]
  byRepo: RepoRunsSummary[]
  byWorkflow: {
    label: string
    runs: number
    failed: number
    p50: number | null
  }[]
  byEvent: {
    label: string
    value: number
  }[]
  /** The repositories the App could not read, with why. */
  unreadable: {
    repo: string
    url: string
    access: Access
  }[]
  /** Repositories read as anyone, out of the address's sixty-an-hour budget. */
  publicRepos: number
  budget: AnonBudget
}
