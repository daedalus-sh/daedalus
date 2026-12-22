import type { ReleaseNote } from '@daedalus/ui/lib/dashboard/github'
import type { RunningVersion } from '@daedalus/ui/lib/dashboard/images'

/** The slice this file answers, for its view. */
export type Data = {
  available: {
    shelfmark: boolean
  }
  shelfmark: {
    running: RunningVersion
    gap: {
      installed: string | null
      note: string
      latest: string | null
      behind: string[]
      releases: ReleaseNote[]
    }
    jobs: {
      title: string
      state: string
      pct: number | null
    }[]
    counts: {
      downloading: number
      queued: number
      done: number
      errors: number
    } | null
  }
}
