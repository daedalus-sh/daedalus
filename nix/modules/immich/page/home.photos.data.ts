// Home › Photos: Immich, read through its module's declared calls
// (../calls.nix): the library's statistics and the server's version.
// The disk and the metrics are the controller's fills.

import type { ModuleCall, PageMeta } from '@daedalus/ui/lib/modules/pages'

export const input = 'home.photos.immich'

type Statistics = {
  photos?: number
  videos?: number
  usage?: number
  usagePhotos?: number
  usageVideos?: number
  usageByUser?: {
    userName?: string
    photos?: number
    videos?: number
    usage?: number
    quotaSizeInBytes?: number | null
  }[]
}

type Version = { major?: number; minor?: number; patch?: number }

export async function load(call: ModuleCall, meta: PageMeta) {
  const [stats, ver] = (await Promise.all([call('statistics'), call('version')])) as [
    Statistics | null,
    Version | null,
  ]

  const version =
    ver?.major === undefined
      ? null
      : `${String(ver.major)}.${String(ver.minor ?? 0)}.${String(ver.patch ?? 0)}`

  return {
    metricsState: 'pending' as const,
    version,
    gap: meta.owned ? meta.emptyGap : await meta.gap('immich-app/immich', version),
    photos: stats?.photos ?? null,
    videos: stats?.videos ?? null,
    usageBytes: stats?.usage ?? null,
    usagePhotos: stats?.usagePhotos ?? null,
    usageVideos: stats?.usageVideos ?? null,
    users: (stats?.usageByUser ?? []).map((u) => ({
      name: u.userName ?? '?',
      photos: u.photos ?? 0,
      videos: u.videos ?? 0,
      usageBytes: u.usage ?? 0,
      // Zero means "no quota" in Immich's API, which is a different claim
      // from a quota of nothing.
      quotaBytes:
        u.quotaSizeInBytes === null || u.quotaSizeInBytes === undefined || u.quotaSizeInBytes === 0
          ? null
          : u.quotaSizeInBytes,
    })),
    // Immich's own storage figure needs a permission its key does not
    // carry; the dataset's figures are the controller's fill.
    disk: { usedBytes: null, freeBytes: null },
  }
}

/** The slice this file answers, for its view. */
export type Data = Awaited<ReturnType<typeof load>>
