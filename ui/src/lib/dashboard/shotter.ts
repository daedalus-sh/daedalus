import type { VersionGap } from './github'

export type ShotCounts = {
  consoleError: number
  consoleWarning: number
  pageError: number
  requestFailed: number
  http4xx: number
  http5xx: number
}

export type ShotRun = {
  id: string
  label: string
  /** The runner finished without throwing. Says nothing about the page — see counts. */
  ok: boolean
  at: number | null
  durationMs: number | null
  shots: number
  counts: ShotCounts
}

export type ShotterData = {
  /** The /shotter mount answered. False = the rebuild that binds it has not landed. */
  available: boolean
  totalRuns: number
  failedRuns: number
  /** When the ledger last moved. Quiet is a reading here, not a fault. */
  updatedAt: number | null
  /** Newest first, from the tail of the ledger. */
  runs: ShotRun[]
  /** Run directories actually on disk — prune keeps ~40; the ledger keeps all. */
  archived: number
  runsBytes: number | null
  /** The newest archived run: its slices for the thumbnails, its log excerpt. */
  latest: {
    id: string
    shots: string[]
    log: string[]
  } | null
}

export type ShotterTab = {
  shotter: ShotterData
  shotterGap: VersionGap
}
