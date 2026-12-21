import { versionGap } from '../../lib/dashboard/github'
import { LEMONADE_REPO } from '../../lib/providers/lemonade-release'
import { CALENDAR_TAG } from '../../lib/release-tags'

// Lemonade's releases, read once from GitHub's release API through the same
// stale-serving cache every changelog on the pages uses (lib/dashboard/
// github.ts: fifteen minutes, the installation token's budget), so neither the
// rail's dot nor a page load asks GitHub again on its own.

/** The newest release, and whether `installed` is behind it; nulls when either is unknown. */
export async function lemonadeUpdate(
  installed: string | null,
): Promise<{ latest: string | null; behind: number }> {
  const gap = await versionGap(LEMONADE_REPO, installed, { tag: CALENDAR_TAG })
  return { latest: gap.latest, behind: gap.behind.length }
}

/** What has been published between `installed` and the newest, with notes: Providers' changelog. */
export function lemonadeNotes(installed: string | null) {
  return versionGap(LEMONADE_REPO, installed, { tag: CALENDAR_TAG })
}
