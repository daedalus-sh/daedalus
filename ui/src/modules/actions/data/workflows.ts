import type { Access, RepoKind } from './github'
import type { RunnerOs } from './parse'

type WorkflowRow = {
  id: string
  name: string
  path: string
  url: string
  state: string
  triggers: string[]
  /** In words where the shape is common, else the expression. */
  schedules: string[]
  /** The runs-on values the file names (see `WorkflowFile.runsOn`). */
  runsOn: string[]
  /** Distinct actions the file uses, `owner/repo`. */
  uses: string[]
  jobs: number
  /** From the window's runs, when readable. */
  runs: number
  failed: number
  p50: number | null
  lastRun: {
    at: string
    conclusion: string | null
    status: string
    url: string
  } | null
}

type RepoWorkflows = {
  repo: string
  kind: RepoKind
  url: string
  access: {
    workflows: Access
    files: Access
    runs: Access
  }
  workflows: WorkflowRow[]
}

export type WorkflowsData = {
  repos: RepoWorkflows[]
  totals: {
    workflows: number
    scheduled: number
    dispatchable: number
    onPush: number
    onPullRequest: number
    /** `runs-on` values by the image they name, across every file; a matrix counts once per image. */
    images: Record<RunnerOs, number>
    selfHosted: number
    /** Every action used, most used first. */
    actions: {
      label: string
      value: number
    }[]
  }
}
