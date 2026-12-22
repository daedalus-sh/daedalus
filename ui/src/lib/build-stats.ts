// What the builder's history says in aggregate, for Apps › Builder: per app,
// how often a build lands and how long it takes; per stage, how long each one
// usually runs; and the latest failures with the line that explains them.
// Pure — the rows come from lib/repo/build-views.ts `buildsSince`.

export type AppBuildStats = {
  app: string
  total: number
  succeeded: number
  failed: number
  /**
   * Succeeded over succeeded + failed. Cancelled and superseded builds are
   * someone's decision, not the builder's result, so they count toward
   * neither. Null when nothing finished either way.
   */
  successRate: number | null
  /** Median hand-off-to-finish of the succeeded builds. */
  medianMs: number | null
  lastAt: string
}

export type StageStats = { phase: string; medianMs: number | null; count: number }

export type BuildFailure = {
  id: string
  app: string
  sha: string
  at: string
  /** The stage it failed in: the row's phase when it names one, else the timeline's reading. */
  phase: string
  /** The first non-empty line of the error, or null when there was none. */
  error: string | null
}

export type BuildStats = {
  total: number
  succeeded: number
  failed: number
  successRate: number | null
  /** Median hand-off-to-finish of every succeeded build. */
  medianMs: number | null
  apps: AppBuildStats[]
  stages: StageStats[]
  failures: BuildFailure[]
}
