import type { VersionGap } from '@daedalus/ui/lib/dashboard/github'

type Transfer = {
  name: string
  pct: number
  state: string
  down: number
  up: number
  /** Null for qBittorrent's "no estimate". */
  etaSeconds: number | null
  size: number
  active: boolean
  ratio: number
}

/** The slice this file answers, for its view. */
export type Data = {
  available: {
    qbt: boolean
    nzb: boolean
  }
  qbt: {
    version: string | null
    gap: VersionGap
    reachable: boolean
    down: number | null
    up: number | null
    sessionDown: number | null
    sessionUp: number | null
    connection: string | null
    freeBytes: number | null
    transfers: Transfer[]
    counts: {
      leeching: number
      seeding: number
      stalled: number
      errored: number
    }
  }
  nzb: {
    version: string | null
    gap: VersionGap
    rate: number | null
    remainingBytes: number | null
    downloadedBytes: number | null
    monthBytes: number | null
    dayBytes: number | null
    paused: boolean
    standby: boolean
    uptimeSeconds: number | null
    downloadSeconds: number | null
    freeBytes: number | null
    servers: {
      id: number
      active: boolean
    }[]
    groups: {
      name: string
      pct: number
      remainingBytes: number
    }[]
  }
}
