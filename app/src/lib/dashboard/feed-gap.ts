// A tab's release gap, left for the controller's feed reader (Daedalus 1.0
// waves 6.2.3 and 6.2.4).
//
// The app asks no release feed for a tab. It leaves a pending gap that
// carries only what runs (`installed`), and the controller's fill
// (agent/src/service/web/daily/inputs/releases.rs) asks the reader for the
// catalog binding with that value and writes the whole gap in its place. A
// gap the app never asks (EMPTY_GAP: nothing to compare) is left as it is on
// both sides. A fill that fails leaves the pending gap, which says so in its
// note.
import { EMPTY_GAP, type VersionGap } from './github'

const PENDING = 'the release feed did not answer'

/** The gap the controller's feed fill completes, from what runs. */
export function pendingGap(running: string | null): VersionGap {
  return { ...EMPTY_GAP, installed: running, note: PENDING }
}
