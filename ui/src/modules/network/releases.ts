import { releaseSources } from '../../lib/release-sources'
import feeds from './feeds.json'

// Where the Network containers' release notes live: the edge and both
// tunnels, plus the speed test General reads.
// Both Gluetun containers track master. See ReleaseSource.branch.
// The intercept proxy (stacks/intercept): mitmproxy's own image.
export const releases = releaseSources(feeds)
