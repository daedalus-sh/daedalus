import type { RepoKind } from './github'
import type { DayBucket, RunnerOs } from './parse'

type OsMinutes = Record<RunnerOs, number>

type RepoMinutes = {
  repo: string
  kind: RepoKind
  url: string
  /** Wall minutes per image, before the multiplier. */
  raw: OsMinutes
  /** Billed minutes, after it. */
  billed: number
  selfHosted: number
  jobs: number
  /** Runs in the window whose jobs were not read (beyond the page's sample). */
  unread: number
}

export type MinutesData = {
  windowDays: number
  month: {
    label: string
    from: string
  }
  allowance: number
  totals: {
    billed: number
    /** Month to date, the same count restricted to this calendar month. */
    billedThisMonth: number
    raw: OsMinutes
    billedByOs: OsMinutes
    selfHosted: number
    jobs: number
    unread: number
    readableRepos: number
  }
  byRepo: RepoMinutes[]
  /** Billed minutes per workflow, the job that dominates each. */
  byWorkflow: {
    label: string
    billed: number
    topJob: string | null
    topJobBilled: number
  }[]
  days: DayBucket[]
  /** What a runner here would have absorbed, by the machine that could host it. */
  saving: {
    os: RunnerOs
    billed: number
    raw: number
    jobs: number
  }[]
  multipliers: OsMinutes
}
