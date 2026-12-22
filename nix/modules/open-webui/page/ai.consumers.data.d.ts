import type { VersionGap } from '@daedalus/ui/lib/dashboard/github'
import type { ImageFreshness } from '@daedalus/ui/lib/dashboard/images'

type Reach = {
  kind: 'model' | 'tool' | 'knowledge'
  name: string
  detail: string
  flag: boolean
}

/** The slice this file answers, for its view. */
export type Data = {
  openWebui: {
    url: string
    version: string | null
    gap: VersionGap
    freshness: ImageFreshness | null
    selfLatest: string | null
    generating: number | null
    reach: Reach[]
    counts: {
      models: number
      tools: number
      knowledge: number
    }
    note: string | null
  }
}
