import type { VersionGap } from '@daedalus/ui/lib/dashboard/github'

type Tone = 'ok' | 'warn' | 'bad' | 'info' | 'muted'

type Request = {
  title: string
  kind: 'movie' | 'tv'
  status: string
  tone: Tone
  by: string
  ageDays: number | null
}

/** The slice this file answers, for its view. */
export type Data = {
  seerr: {
    version: string | null
    gap: VersionGap
    selfBehind: number | null
    counts: {
      total: number | null
      pending: number | null
      approved: number | null
      processing: number | null
      available: number | null
      declined: number | null
    }
    requests: Request[]
    people: {
      name: string
      requests: number
    }[]
  }
}
