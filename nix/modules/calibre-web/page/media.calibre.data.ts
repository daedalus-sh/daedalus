// Media › Calibre: the book shelf, read through its module's declared call
// (../calls.nix). /opds is on calibre-web's forward-auth bypass and takes its
// own basic auth, which the reader holds. The version is the image's tag; the
// disk and the metrics are the controller's fills.

import type { ModuleCall, PageMeta } from '@daedalus/ui/lib/modules/pages'

export const input = 'media.calibre.stats'

/** The release gaps on this tab, its own and a joined page's (6.2.4). */
const FEEDS = 'media.calibre.feeds'

type Stats = { books?: number; authors?: number; categories?: number; series?: number }

export async function load(call: ModuleCall, meta: PageMeta) {
  const version = await meta.imageTag('calibre-web')

  const [stats, gap] = await Promise.all([
    call('stats') as Promise<Stats | null>,
    // While the controller holds `media.calibre.feeds` its feed reader fills
    // the gap (binding `calibre-web`) from the pending one left here.
    meta.owns(FEEDS)
      ? { ...meta.emptyGap, installed: version, note: 'the release feed did not answer' }
      : meta.gap('crocodilestick/Calibre-Web-Automated', version, {
          tag: '^[Vv]?(\\d+\\.\\d+\\.\\d+)$',
        }),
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
