import { WINDOW_DAYS } from './collect'
import type { RepoKind } from './github'
import { type DayBucket, dayMinutes, MINUTE_MULTIPLIER, type RunnerOs } from './parse'

// The Minutes tab: what the month has cost in GitHub-hosted minutes, counted
// the way GitHub bills them — per job, rounded up, times the image's
// multiplier — and what a runner on one of this network's machines would
// have taken off that.
//
// GitHub's own meter (the billing endpoint) needs a user token with the
// `user` scope, which nothing on this box holds; the count here is from the
// jobs the page can read, which is exact for them and blind to the rest. The
// page says how many runs it did not read.
//
// The count is the controller's (`actions.minutes.github`, the App's reads in
// Rust): it fills every field over what an empty collection gives. 6.1.6
// removed the app's reads.

/** GitHub Free: 2,000 hosted minutes a month for private repositories. Public ones are free. */
const FREE_PLAN_MINUTES = 2_000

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
  month: { label: string; from: string }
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
  byWorkflow: { label: string; billed: number; topJob: string | null; topJobBilled: number }[]
  days: DayBucket[]
  /** What a runner here would have absorbed, by the machine that could host it. */
  saving: { os: RunnerOs; billed: number; raw: number; jobs: number }[]
  multipliers: OsMinutes
}

const zero = (): OsMinutes => ({ linux: 0, windows: 0, macos: 0, unknown: 0 })

export async function loadMinutes(): Promise<MinutesData> {
  const now = Date.now()
  const monthStart = new Date(now)
  monthStart.setUTCDate(1)
  monthStart.setUTCHours(0, 0, 0, 0)
  return {
    windowDays: WINDOW_DAYS,
    month: {
      label: monthStart.toLocaleDateString('en-US', {
        month: 'long',
        year: 'numeric',
        timeZone: 'UTC',
      }),
      from: monthStart.toISOString().slice(0, 10),
    },
    allowance: FREE_PLAN_MINUTES,
    totals: {
      billed: 0,
      billedThisMonth: 0,
      raw: zero(),
      billedByOs: zero(),
      selfHosted: 0,
      jobs: 0,
      unread: 0,
      readableRepos: 0,
    },
    byRepo: [],
    byWorkflow: [],
    days: dayMinutes(new Map(), WINDOW_DAYS, now),
    saving: [],
    multipliers: MINUTE_MULTIPLIER,
  }
}
