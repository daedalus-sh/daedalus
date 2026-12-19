// Media › Calibre: the book shelf, read through its module's declared call
// (../calls.nix). /opds is on calibre-web's forward-auth bypass and takes its
// own basic auth, which the reader holds. The version is the image's tag; the
// disk and the metrics are the controller's fills.

import type { ModuleCall, PageMeta } from '@daedalus/ui/lib/modules/pages'

export const input = 'media.calibre.stats'

type Stats = { books?: number; authors?: number; categories?: number; series?: number }

export async function load(call: ModuleCall, meta: PageMeta) {
  const version = await meta.imageTag('calibre-web')

  const [stats, gap] = await Promise.all([
    call('stats') as Promise<Stats | null>,
    // Asked even while the controller fills the tab, as before.
    meta
      .imageTag('calibre-web')
      .then((v) =>
        meta.gap('crocodilestick/Calibre-Web-Automated', v, { tag: '^[Vv]?(\\d+\\.\\d+\\.\\d+)$' }),
      ),
  ])

  return {
    metricsState: 'pending' as const,
    version,
    gap,
    books: stats?.books ?? null,
    authors: stats?.authors ?? null,
    series: stats?.series ?? null,
    categories: stats?.categories ?? null,
    disk: { usedBytes: null, freeBytes: null },
  }
}

/** The slice this file answers, for its view. */
export type Data = Awaited<ReturnType<typeof load>>
