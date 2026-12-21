// Media › Downloaders, Shelfmark's slice: the books it is fetching. Its jobs
// and counts are the controller's (`media.downloaders.shelfmark`: the modules
// reader, through the module's declared call in ../calls.nix over the
// reader's link into the VPN exit): it fills them over what an unanswered
// read leaves. 6.1.6 removed the page's read. Here rather than beside the
// shelf it fills: it is one of the downloaders.

import type { ModuleCall, PageMeta } from '@daedalus/ui/lib/modules/pages'

export const input = 'media.downloaders.shelfmark'

export async function load(_call: ModuleCall, meta: PageMeta) {
  // Pinned by digest to a moving `:latest`, so only the image's label knows.
  const running = await meta.imageVersion('shelfmark')

  // The controller's feed reader fills the gap (`media.downloaders.feeds`,
  // binding `shelfmark`, whose `notesWhenUnknown` shows what shipped the day
  // the publisher stops setting the label) from the pending one left here.
  const gap = {
    ...meta.emptyGap,
    installed: running.version,
    note: 'the release feed did not answer',
  }

  return {
    available: { shelfmark: true },
    shelfmark: {
      running,
      gap,
      jobs: [] as { title: string; state: string; pct: number | null }[],
      counts: null as {
        downloading: number
        queued: number
        done: number
        errors: number
      } | null,
    },
  }
}

/** The slice this file answers, for its view. */
export type Data = Awaited<ReturnType<typeof load>>
