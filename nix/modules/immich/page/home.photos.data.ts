// Home › Photos: Immich. The library's statistics and the server's version
// are the controller's (`home.photos.immich`: the modules reader, through the
// module's declared calls in ../calls.nix), and so are the disk and the
// metrics: it fills each field this leaves as an unanswered read leaves it.
// 6.1.6 removed the page's reads.

import type { ModuleCall, PageMeta } from '@daedalus/ui/lib/modules/pages'

export const input = 'home.photos.immich'

export async function load(_call: ModuleCall, meta: PageMeta) {
  return {
    metricsState: 'pending' as const,
    version: null as string | null,
    gap: meta.emptyGap,
    photos: null as number | null,
    videos: null as number | null,
    usageBytes: null as number | null,
    usagePhotos: null as number | null,
    usageVideos: null as number | null,
    users: [] as {
      name: string
      photos: number
      videos: number
      usageBytes: number
      /** Null is "no quota": Immich's zero, a different claim from a quota of nothing. */
      quotaBytes: number | null
    }[],
    // Immich's own storage figure needs a permission its key does not
    // carry; the dataset's figures are the controller's fill.
    disk: { usedBytes: null as number | null, freeBytes: null as number | null },
  }
}

/** The slice this file answers, for its view. */
export type Data = Awaited<ReturnType<typeof load>>
