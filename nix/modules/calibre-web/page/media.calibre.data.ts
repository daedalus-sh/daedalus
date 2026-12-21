// Media › Calibre: the book shelf. Its counts are the controller's
// (`media.calibre.stats`: the modules reader, through the module's declared
// call in ../calls.nix; /opds is on calibre-web's forward-auth bypass and takes
// its own basic auth, which the reader holds), and so are the disk and the
// metrics: it fills them over what an unanswered read leaves. 6.1.6 removed
// the page's read. The version is the image's tag.

import type { ModuleCall, PageMeta } from '@daedalus/ui/lib/modules/pages'

export const input = 'media.calibre.stats'

/** The release gaps on this tab, its own and a joined page's (6.2.4). */
const FEEDS = 'media.calibre.feeds'

export async function load(_call: ModuleCall, meta: PageMeta) {
  const version = await meta.imageTag('calibre-web')
  // While the controller holds `media.calibre.feeds` its feed reader fills
  // the gap (binding `calibre-web`) from the pending one left here.
  const gap = meta.owns(FEEDS)
    ? { ...meta.emptyGap, installed: version, note: 'the release feed did not answer' }
    : await meta.gap('crocodilestick/Calibre-Web-Automated', version, {
        tag: '^[Vv]?(\\d+\\.\\d+\\.\\d+)$',
      })

  return {
    metricsState: 'pending' as const,
    version,
    gap,
    books: null as number | null,
    authors: null as number | null,
    series: null as number | null,
    categories: null as number | null,
    disk: { usedBytes: null, freeBytes: null },
  }
}

/** The slice this file answers, for its view. */
export type Data = Awaited<ReturnType<typeof load>>
