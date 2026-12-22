import type { ReleaseNote } from '@daedalus/ui/lib/dashboard/github'

type FlowRow = {
  id: string
  name: string | null
  active: boolean | null
  runs: number
  failed: number
  medianMs: number | null
  everyMs: number | null
  ago: string
  /** The draft differs from what a schedule runs: edited, not published. */
  unpublished: boolean
  /** Ran on a cadence and has missed it. */
  stalled: boolean
}

/** The slice this file answers, for its view. */
export type Data = {
  n8n: {
    url: string
    version: string | null
    gap: {
      installed: string | null
      note: string
      latest: string | null
      behind: string[]
      releases: ReleaseNote[]
    }
    daily: {
      date: string
      runs: number
      failed: number
    }[]
    window: {
      days: number
      runs: number
      failed: number
      running: number
      medianMs: number | null
    }
    flows: FlowRow[]
    failures: {
      name: string
      ago: string
    }[]
    partial: boolean
    archived: number
    note: string | null
    nameNote: string | null
  }
}
