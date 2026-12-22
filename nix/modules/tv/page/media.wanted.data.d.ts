import type { VersionGap } from '@daedalus/ui/lib/dashboard/github'

/** The slice this file answers, for its view. */
export type Data = {
  bazarr: {
    version: string | null
    gap: VersionGap
    wanted: {
      episodes: number | null
      movies: number | null
    }
    linked: {
      sonarr: string | null
      radarr: string | null
    }
    providers: {
      name: string
      status: string
      retry: string
      ok: boolean
    }[]
    subgen: string | null
  }
}
