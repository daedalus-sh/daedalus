import { releaseSources } from '../../lib/release-sources'
import feeds from './feeds.json'

// Where the AI containers' release notes live.
// Hermes was tagged `vYYYY.M.D` (the image tag is the same string), titled "Hermes Agent
// v0.21.N (vYYYY.M.D)"; since v0.21.6 the tag is `v0.21.N` and the name has no
// calendar part. The image tag is the calendar one, so releases are ordered by
// the engine number in the NAME and `tag` only locates the running release.
export const releases = releaseSources(feeds)
