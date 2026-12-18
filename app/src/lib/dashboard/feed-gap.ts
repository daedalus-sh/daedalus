// A tab's release and commit gaps through the controller's feed reader
// (Daedalus 1.0 wave 6.2.3): `versionGap` and `commitsSince`, unless the
// controller owns input `id` (site/dispatch.json at `rust`).
//
// Then the app asks no feed. It leaves a pending gap that carries only what
// runs (`installed`, a commit gap's `running`), and the controller's fill
// (agent/src/service/web/daily/inputs/feeds.rs) asks the reader for the
// catalog binding with that value and writes the whole gap in its place. A
// gap the app never asks (EMPTY_GAP, EMPTY_COMMITS: nothing to compare) is
// left as it is on both sides. A fill that fails leaves the pending gap,
// which says so in its note.
import { controllerInput } from '../../core/bridge'
import {
  type CommitGap,
  commitsSince,
  EMPTY_COMMITS,
  EMPTY_GAP,
  type GapOptions,
  type VersionGap,
  versionGap,
} from './github'

const PENDING = 'the release feed did not answer'

export function feedGap(
  id: string,
  repo: string,
  running: string | null,
  opts?: GapOptions,
): Promise<VersionGap> {
  return controllerInput(id)
    ? Promise.resolve({ ...EMPTY_GAP, installed: running, note: PENDING })
    : versionGap(repo, running, opts)
}

export function feedCommits(
  id: string,
  repo: string,
  sha: string | null,
  branch?: string,
): Promise<CommitGap> {
  if (!controllerInput(id)) return commitsSince(repo, sha, branch)
  return Promise.resolve(
    sha === null || sha === '' ? EMPTY_COMMITS : { ...EMPTY_COMMITS, running: sha, note: PENDING },
  )
}
