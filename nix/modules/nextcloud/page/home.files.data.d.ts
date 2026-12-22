import type { VersionGap } from '@daedalus/ui/lib/dashboard/github'

/** The slice this file answers, for its view. */
export type Data = {
  version: string | null
  gap: VersionGap
  freeBytes: number | null
  numFiles: number | null
  storages: number | null
  users: {
    total: number | null
    disabled: number | null
  }
  shares: {
    total: number | null
    link: number | null
    linkNoPassword: number | null
    user: number | null
    group: number | null
    mail: number | null
  }
  active: {
    m5: number | null
    h1: number | null
    d1: number | null
    d7: number | null
  }
  db: {
    type: string | null
    version: string | null
    sizeBytes: number | null
  }
  php: {
    version: string | null
    opcacheHitRate: number | null
  }
  cache: string | null
}
