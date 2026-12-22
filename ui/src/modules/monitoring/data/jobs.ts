import type { VersionGap } from '../../../lib/dashboard/github'
import type { RunningVersion } from '../../../lib/dashboard/images'

// The Jobs tab: healthchecks' roster joined to the monitoredJobs registry and
// the host's timer table. The fetches are loadJobs; the join and the ranking
// are the pure `joinJobs` and `rankChecks` beneath it.

/**
 * Every scheduled job, and whether anything would notice it stopping.
 *
 * healthchecks' roster joined to the registry that says which jobs were MEANT
 * to be watched. The interesting row is a job declared with a healthchecks
 * slug that healthchecks has never heard of — a dead-man's-switch armed in
 * nix that never fired once.
 *
 * The distinction the registry carries and neither system knows:
 *   - `email`  → a run that FAILS sends mail.
 *   - `slug`   → a run that stops HAPPENING pages through healthchecks.
 * A job with mail and no slug cannot report that it was never started, which
 * is the failure mode a timer actually has.
 */
export type JobsData = {
  checks: {
    name: string
    status: string
    lastPingAgo: number | null
    dueIn: number | null
    pings: number
  }[]
  summary: { up: number; down: number; late: number } | null
  jobs: {
    unit: string
    email: boolean
    slug: string | null
    /** Its healthchecks row, when the slug resolves to one. */
    status: string | null
    lastPingAgo: number | null
    /**
     * The OUTCOME, from the host snapshot's timer table — what actually
     * happened, next to the two columns about what would be noticed. Null
     * throughout for a job with no timer (boot oneshots, path units): their
     * absence from the timer list is itself information, so the row stays
     * and the columns read as dashes.
     */
    lastRunAgo: number | null
    result: string | null
    exitStatus: number | null
    nextIn: number | null
  }[]
  /** Timers running on the box that no monitoredJobs entry watches. */
  unwatchedTimers: number
  /** Declared with a slug that healthchecks does not know. */
  orphaned: string[]
  /** Watched by mail only — cannot report never having run. */
  emailOnly: number
  /** From the image: healthchecks' API is about checks, not about itself. */
  running: RunningVersion
  gap: VersionGap
}
