import type { ReleaseNote } from '@daedalus/ui/lib/dashboard/github'

/** The slice this file answers, for its view. */
export type Data = {
  metricsState: 'pending'
  version: string | null
  gap: {
    installed: string | null
    note: string
    latest: string | null
    behind: string[]
    releases: ReleaseNote[]
  }
  books: number | null
  authors: number | null
  series: number | null
  categories: number | null
  disk: {
    usedBytes: null
    freeBytes: null
  }
}
