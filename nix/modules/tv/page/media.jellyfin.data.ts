// Media › Jellyfin: the server, the library's counts, who is playing and who
// has an account are the controller's (`media.jellyfin.server`: the modules
// reader, through the tv module's declared calls in ../calls.nix), and so are
// the disk and the growth line: it fills each field this leaves as an
// unanswered read leaves it, the release gap included. 6.1.6 removed the
// page's reads.

import type { ModuleCall, PageMeta } from '@daedalus/ui/lib/modules/pages'

export const input = 'media.jellyfin.server'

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

export async function load(_call: ModuleCall, meta: PageMeta) {
  return {
    metricsState: 'pending' as const,
    version: null as string | null,
    gap: meta.emptyGap,
    serverName: null as string | null,
    pendingRestart: false,
    playing: [] as Playing[],
    counts: {
      movies: null as number | null,
      series: null as number | null,
      episodes: null as number | null,
    },
    library: { usedBytes: null, freeBytes: null, growth: [] as number[] },
    people: [] as { name: string; lastSeenDays: number | null; lastLoginDays: number | null }[],
  }
}

/** The slice this file answers, for its view. */
export type Data = Awaited<ReturnType<typeof load>>
