// Media › Wanted, Bazarr's slice (with Subgen, which runs beside it in
// gluetun's netns): read through the tv module's declared calls
// (../calls.nix). Sonarr, Radarr and Recyclarr come from the category's
// loader, Seerr from its own module.

import type { ModuleCall, PageMeta } from '@daedalus/ui/lib/modules/pages'

export const input = 'media.wanted.bazarr'

export async function load(call: ModuleCall, meta: PageMeta) {
  const [status, eps, movies, providers, subgen] = (await Promise.all([
    call('bazarr-status'),
    call('bazarr-episodes'),
    call('bazarr-movies'),
    call('bazarr-providers'),
    call('subgen-status'),
  ])) as [
    { data?: { bazarr_version?: string; sonarr_version?: string; radarr_version?: string } } | null,
    { total?: number } | null,
    { total?: number } | null,
    { data?: { name?: string; status?: string; retry?: string }[] } | null,
    { version?: string } | null,
  ]

  const version = status?.data?.bazarr_version ?? null

  return {
    bazarr: {
      version,
      gap: meta.owned ? meta.emptyGap : await meta.gap('morpheus65535/bazarr', version),
      wanted: { episodes: eps?.total ?? null, movies: movies?.total ?? null },
      // What Bazarr thinks the *arrs are running: a cross-check, cheaply.
      linked: {
        sonarr: status?.data?.sonarr_version ?? null,
        radarr: status?.data?.radarr_version ?? null,
      },
      // A provider Bazarr has throttled answers nothing and reports no error.
      providers: (providers?.data ?? []).map((p) => ({
        name: p.name ?? '?',
        status: p.status ?? 'unknown',
        retry: p.retry ?? '-',
        ok: p.status === 'Good',
      })),
      // `Subgen 2026.07.3, stable-ts 2.19.1, faster-whisper 1.2.1 (Standalone)`:
      // the first of the three names the container.
      subgen: /^Subgen\s+(\S+?),/.exec(subgen?.version ?? '')?.[1] ?? null,
    },
  }
}

/** The slice this file answers, for its view. */
export type Data = Awaited<ReturnType<typeof load>>
