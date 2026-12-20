// Media › Wanted, Seerr's slice: read through its module's declared calls
// (../calls.nix). The tab's payload holds each service under its own key;
// Sonarr, Radarr and Recyclarr come from the category's loader.

import type { ModuleCall, PageMeta } from '@daedalus/ui/lib/modules/pages'

export const input = 'media.wanted.seerr'

type Tone = 'ok' | 'warn' | 'bad' | 'info' | 'muted'

type Request = {
  type?: string
  status?: number
  createdAt?: string
  media?: { tmdbId?: number; status?: number }
  requestedBy?: { displayName?: string; username?: string }
}

/**
 * A request's status, as words. 1 waits for somebody to say yes and 3 was
 * refused; the rest means the machinery has it.
 */
const REQUEST_STATE: Record<number, { label: string; tone: Tone }> = {
  1: { label: 'pending', tone: 'warn' },
  2: { label: 'approved', tone: 'info' },
  3: { label: 'declined', tone: 'bad' },
  4: { label: 'failed', tone: 'bad' },
  5: { label: 'available', tone: 'ok' },
}

function daysSince(stamp: string | undefined, now: number): number | null {
  if (stamp === undefined || stamp === '') return null
  const t = Date.parse(stamp)
  if (!Number.isFinite(t)) return null
  return Math.max(0, Math.floor((now - t) / 86_400_000))
}

/** Runs the tasks at most `width` at a time, answers in their order. */
async function pool<T>(tasks: (() => Promise<T>)[], width: number): Promise<T[]> {
  const out: T[] = new Array(tasks.length)
  let next = 0
  const worker = async () => {
    while (next < tasks.length) {
      const i = next++
      out[i] = await (tasks[i] as () => Promise<T>)()
    }
  }
  await Promise.all(Array.from({ length: Math.min(width, tasks.length) }, worker))
  return out
}

async function titleOf(
  call: ModuleCall,
  kind: 'movie' | 'tv',
  tmdbId: number | undefined,
): Promise<string | null> {
  if (tmdbId === undefined) return null
  const b = (await call('title', { kind, id: String(tmdbId) })) as {
    title?: string
    name?: string
    releaseDate?: string
    firstAirDate?: string
  } | null
  if (b === null) return null
  // A film has `title`, a series has `name`.
  const title = b.title ?? b.name
  if (title === undefined) return null
  const year = (b.releaseDate ?? b.firstAirDate ?? '').slice(0, 4)
  return year === '' ? title : `${title} (${year})`
}

export async function load(call: ModuleCall, meta: PageMeta) {
  const now = Date.now()
  const [status, counts, list, users] = (await Promise.all([
    call('status'),
    call('count'),
    call('requests'),
    call('users'),
  ])) as [
    { version?: string; commitsBehind?: number } | null,
    {
      total?: number
      pending?: number
      approved?: number
      processing?: number
      available?: number
      declined?: number
    } | null,
    { results?: Request[] } | null,
    { results?: { displayName?: string; username?: string; requestCount?: number }[] } | null,
  ]

  const version = status?.version ?? null
  const rows = list?.results ?? []

  // A request carries a tmdbId and nothing else: one lookup per title,
  // which Seerr answers from its own cache. Pooled: eight cold lookups at
  // once is a burst the service has no need of.
  const titles = await pool(
    rows.map((r) => () => titleOf(call, r.type === 'tv' ? 'tv' : 'movie', r.media?.tmdbId)),
    4,
  )

  return {
    seerr: {
      version,
      // The controller's fill reads it beside the version (media.wanted.seerr).
      gap: meta.owned ? meta.emptyGap : await meta.gap('seerr-team/seerr', version),
      selfBehind: status?.commitsBehind ?? null,
      counts: {
        total: counts?.total ?? null,
        pending: counts?.pending ?? null,
        approved: counts?.approved ?? null,
        processing: counts?.processing ?? null,
        available: counts?.available ?? null,
        declined: counts?.declined ?? null,
      },
      requests: rows.map((r, i) => {
        const state = REQUEST_STATE[r.status ?? 0] ?? { label: 'unknown', tone: 'muted' as const }
        return {
          title: titles[i] ?? `#${String(r.media?.tmdbId ?? 0)}`,
          kind: r.type === 'tv' ? ('tv' as const) : ('movie' as const),
          // The media's own status wins where it is further along: a request
          // can sit "approved" long after its file arrived.
          ...(r.status === 2 && r.media?.status === 5
            ? { status: 'available', tone: 'ok' as const }
            : { status: state.label, tone: state.tone }),
          by: r.requestedBy?.displayName ?? r.requestedBy?.username ?? 'someone',
          ageDays: daysSince(r.createdAt, now),
        }
      }),
      people: (users?.results ?? [])
        .map((u) => ({ name: u.displayName ?? u.username ?? '?', requests: u.requestCount ?? 0 }))
        .filter((u) => u.requests > 0)
        .sort((a, b) => b.requests - a.requests),
    },
  }
}

/** The slice this file answers, for its view. */
export type Data = Awaited<ReturnType<typeof load>>
