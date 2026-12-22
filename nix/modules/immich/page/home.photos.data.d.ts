import type { VersionGap } from '@daedalus/ui/lib/dashboard/github'

/** The slice this file answers, for its view. */
export type Data = {
  metricsState: 'pending'
  version: string | null
  gap: VersionGap
  photos: number | null
  videos: number | null
  usageBytes: number | null
  usagePhotos: number | null
  usageVideos: number | null
  users: {
    name: string
    photos: number
    videos: number
    usageBytes: number
    /** Null is "no quota": Immich's zero, a different claim from a quota of nothing. */
    quotaBytes: number | null
  }[]
  disk: {
    usedBytes: number | null
    freeBytes: number | null
  }
}
