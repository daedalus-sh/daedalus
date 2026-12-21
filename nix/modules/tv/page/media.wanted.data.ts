// Media › Wanted, Bazarr's slice (with Subgen, which runs beside it in
// gluetun's netns). Its status, wanted counts, providers and Subgen's version
// are the controller's (`media.wanted.bazarr`: the modules reader, through
// the tv module's declared calls in ../calls.nix): it fills each field this
// leaves as an unanswered read leaves it, the release gap included. 6.1.6
// removed the page's reads. Sonarr, Radarr and Recyclarr come from the
// category's loader, Seerr from its own module.

import type { ModuleCall, PageMeta } from '@daedalus/ui/lib/modules/pages'

export const input = 'media.wanted.bazarr'

export async function load(_call: ModuleCall, meta: PageMeta) {
  return {
    bazarr: {
      version: null as string | null,
      gap: meta.emptyGap,
      wanted: { episodes: null as number | null, movies: null as number | null },
      // What Bazarr thinks the *arrs are running: a cross-check, cheaply.
      linked: { sonarr: null as string | null, radarr: null as string | null },
      // A provider Bazarr has throttled answers nothing and reports no error.
      providers: [] as { name: string; status: string; retry: string; ok: boolean }[],
      subgen: null as string | null,
    },
  }
}

/** The slice this file answers, for its view. */
export type Data = Awaited<ReturnType<typeof load>>
