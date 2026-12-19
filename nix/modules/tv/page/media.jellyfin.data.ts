// Media › Jellyfin, read through the tv module's declared calls
// (../calls.nix): the server, the library's counts, who is playing and who
// has an account. The disk and the growth line are the controller's fills.

import type { ModuleCall, PageMeta } from '@daedalus/ui/lib/modules/pages'

export const input = 'media.jellyfin.server'

type Session = {
  UserName?: string
  DeviceName?: string
  NowPlayingItem?: { Name?: string; SeriesName?: string; RunTimeTicks?: number }
  PlayState?: { PositionTicks?: number; IsPaused?: boolean; PlayMethod?: string }
}
type User = { Name?: string; LastActivityDate?: string; LastLoginDate?: string }

function daysSince(stamp: string | undefined, now: number): number | null {
  if (stamp === undefined || stamp === '') return null
  const t = Date.parse(stamp)
  if (!Number.isFinite(t)) return null
  return Math.max(0, Math.floor((now - t) / 86_400_000))
}

export async function load(call: ModuleCall, meta: PageMeta) {
  const now = Date.now()
  const [info, counts, sessions, users] = (await Promise.all([
    call('jellyfin-info'),
    call('jellyfin-counts'),
    call('jellyfin-sessions'),
    call('jellyfin-users'),
  ])) as [
    { Version?: string; ServerName?: string; HasPendingRestart?: boolean } | null,
    { MovieCount?: number; SeriesCount?: number; EpisodeCount?: number } | null,
    Session[] | null,
    User[] | null,
  ]
  const version = info?.Version ?? null

  return {
    metricsState: 'pending' as const,
    version,
    // Two-or-three segments: a `.0` release is tagged `v12.0`, and a pattern
    // that matched three alone would drop the release most worth noticing.
    gap: meta.owned
      ? meta.emptyGap
      : await meta.gap('jellyfin/jellyfin', version, { tag: '^v?(\\d+\\.\\d+(?:\\.\\d+)?)$' }),
    serverName: info?.ServerName ?? null,
    pendingRestart: info?.HasPendingRestart === true,
    // Only sessions playing something: every poller holds an idle session
    // for a while, which would report an audience that is not in the room.
    playing: (sessions ?? [])
      .filter((s) => s.NowPlayingItem !== undefined)
      .map((s) => {
        const item = s.NowPlayingItem
        const runtime = item?.RunTimeTicks ?? 0
        const position = s.PlayState?.PositionTicks ?? 0
        return {
          user: s.UserName ?? 'someone',
          title: item?.SeriesName ?? item?.Name ?? 'something',
          sub: item?.SeriesName === undefined ? null : (item.Name ?? null),
          pct: runtime > 0 ? (position / runtime) * 100 : null,
          paused: s.PlayState?.IsPaused === true,
          device: s.DeviceName ?? null,
          // Transcode vs DirectPlay: a quiet box or a pegged iGPU.
          method: s.PlayState?.PlayMethod ?? null,
        }
      }),
    counts: {
      movies: counts?.MovieCount ?? null,
      series: counts?.SeriesCount ?? null,
      episodes: counts?.EpisodeCount ?? null,
    },
    library: { usedBytes: null, freeBytes: null, growth: [] as number[] },
    people: (users ?? [])
      .map((u) => ({
        name: u.Name ?? '?',
        lastSeenDays: daysSince(u.LastActivityDate, now),
        lastLoginDays: daysSince(u.LastLoginDate, now),
      }))
      .sort((a, b) => (a.lastSeenDays ?? 1e9) - (b.lastSeenDays ?? 1e9)),
  }
}

/** The slice this file answers, for its view. */
export type Data = Awaited<ReturnType<typeof load>>
