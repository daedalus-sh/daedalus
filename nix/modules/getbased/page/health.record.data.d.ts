import type { ReleaseNote } from '@daedalus/ui/lib/dashboard/github'
import type { CommitGap } from '@daedalus/ui/lib/modules/pages'

/** The slice this file answers, for its view. */
export type Data = {
  url: string
  relayUrl: string
  build: CommitGap
  relay: {
    version: string | null
    gap: {
      installed: string | null
      note: string
      latest: string | null
      behind: string[]
      releases: ReleaseNote[]
    }
  }
  agents: {
    build: CommitGap
    rag: {
      version: string | null
      url: string
      health: {
        ready: boolean
        chunks: number
      } | null
    }
    library: {
      version: string | null
      url: string
    }
    mcp: {
      version: string | null
    }
  }
}
