// Media › Wanted, Seerr's slice. Its status, counts, requests (with each
// title Seerr resolves from its cache) and people are the controller's
// (`media.wanted.seerr`: the modules reader, through the module's declared
// calls in ../calls.nix): it fills each field this leaves as an unanswered
// read leaves it, the release gap included. 6.1.6 removed the page's reads.
// The tab's payload holds each service under its own key; Sonarr, Radarr and
// Recyclarr come from the category's loader.

import type { ModuleCall, PageMeta } from '@daedalus/ui/lib/modules/pages'

export const input = 'media.wanted.seerr'

type Tone = 'ok' | 'warn' | 'bad' | 'info' | 'muted'

type Request = {
  title: string
  kind: 'movie' | 'tv'
  status: string
  tone: Tone
  by: string
  ageDays: number | null
}

const none = null as number | null

export async function load(_call: ModuleCall, meta: PageMeta) {
  return {
    seerr: {
      version: null as string | null,
      gap: meta.emptyGap,
      selfBehind: none,
      counts: {
        total: none,
        pending: none,
        approved: none,
        processing: none,
        available: none,
        declined: none,
      },
      requests: [] as Request[],
      people: [] as { name: string; requests: number }[],
    },
  }
}

/** The slice this file answers, for its view. */
export type Data = Awaited<ReturnType<typeof load>>
