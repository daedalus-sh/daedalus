import { type BuildSummary, isOpenBuild } from '../../lib/build-display'
import type { BuildState } from '../../lib/builds'
import { fetchBuilds } from '../../server/builds'
import { type Live, live } from '../live'
import type { DotState } from '../viz'

// What an app's builds say of themselves, for its first page and its What changed.

const SAYS: Record<BuildState, string> = {
  queued: 'Waiting',
  cloning: 'Building',
  detecting: 'Building',
  checking: 'Building',
  building: 'Building',
  publishing: 'Building',
  succeeded: 'Built',
  failed: 'Failed',
  cancelled: 'Stopped',
  superseded: 'Skipped',
}
export const buildSays = (s: BuildState) => SAYS[s]
export const buildDot = (s: BuildState): DotState =>
  s === 'failed' ? 'bad' : s === 'succeeded' ? 'ok' : isOpenBuild(s) ? 'run' : 'off'

/** Who asked for a build. */
export function askedBy(b: Pick<BuildSummary, 'requestedBy' | 'actor'>): string {
  if (b.actor?.startsWith('mcp:') === true) return 'Claude'
  if (b.requestedBy === 'webhook') return 'A push'
  if (b.requestedBy === 'sweep') return 'The hourly look'
  return b.actor ?? 'You'
}

/** The build people get now: the newest that went live. */
export const liveBuild = (all: readonly BuildSummary[], sha?: string | null) =>
  all.find(
    (b) =>
      b.state === 'succeeded' &&
      b.publish === 'live' &&
      (sha == null || b.sha.startsWith(sha) || sha.startsWith(b.sha)),
  )

const READS = new Map<string, () => Live<BuildSummary[]>>()

/** An app's newest builds, asked again while the page is open. */
export function useBuilds(app: string): Live<BuildSummary[]> {
  let use = READS.get(app)
  if (use === undefined) {
    use = live(async () => (await fetchBuilds({ data: { app, limit: 50 } })) ?? [], 15_000)
    READS.set(app, use)
  }
  return use()
}
