// Media › Downloaders, Shelfmark's slice: the books it is fetching, read
// through its module's declared call (../calls.nix) over the reader's link
// into the VPN exit. Here rather than beside the shelf it fills: it is one
// of the downloaders.

import type { ModuleCall, PageMeta } from '@daedalus/ui/lib/modules/pages'

export const input = 'media.downloaders.shelfmark'

/** Keyed by state, then by job id; only the title and progress come back. */
type Status = Record<string, Record<string, { title?: string; progress?: number }>>

export async function load(call: ModuleCall, meta: PageMeta) {
  const [status, running] = await Promise.all([
    call('status') as Promise<Status | null>,
    // Pinned by digest to a moving `:latest`, so only the image's label knows.
    meta.imageVersion('shelfmark'),
  ])

  // The controller's feed reader fills the gap (`media.downloaders.feeds`,
  // binding `shelfmark`, whose `notesWhenUnknown` shows what shipped the day
  // the publisher stops setting the label) from the pending one left here.
  const gap = {
    ...meta.emptyGap,
    installed: running.version,
    note: 'the release feed did not answer',
  }

  const bucket = (state: string) => Object.values(status?.[state] ?? {})

  return {
    available: { shelfmark: true },
    shelfmark: {
      running,
      gap,
      jobs: ['downloading', 'resolving', 'locating', 'queued', 'error']
        .flatMap((state) =>
          bucket(state).map((j) => ({
            title: j.title ?? 'untitled',
            state,
            pct: typeof j.progress === 'number' ? j.progress : null,
          })),
        )
        .slice(0, 12),
      counts:
        status === null
          ? null
          : {
              downloading: bucket('downloading').length,
              queued:
                bucket('queued').length + bucket('resolving').length + bucket('locating').length,
              done: bucket('complete').length,
              errors: bucket('error').length,
            },
    },
  }
}

/** The slice this file answers, for its view. */
export type Data = Awaited<ReturnType<typeof load>>
