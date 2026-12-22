import type { VersionGap } from '@daedalus/ui/lib/dashboard/github'

type Playing = {
  user: string
  title: string
  sub: string | null
  pct: number | null
  paused: boolean
  device: string | null
  /** Transcode vs DirectPlay: a quiet box or a pegged iGPU. */
  method: string | null
}

/** The slice this file answers, for its view. */
export type Data = {
  metricsState: 'pending'
  version: string | null
  gap: VersionGap
  serverName: string | null
  pendingRestart: boolean
  playing: Playing[]
  counts: {
    movies: number | null
    series: number | null
    episodes: number | null
  }
  library: {
    usedBytes: null
    freeBytes: null
    growth: number[]
  }
  people: {
    name: string
    lastSeenDays: number | null
    lastLoginDays: number | null
  }[]
}
