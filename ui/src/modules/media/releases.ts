import { releaseSources } from '../../lib/release-sources'
import feeds from './feeds.json'

// Where the Media containers' release notes live: the chain, and the three
// sidecars whose logs are folded under it.
export const releases = releaseSources(feeds)
