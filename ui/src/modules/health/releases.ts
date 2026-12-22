import { releaseSources } from '../../lib/release-sources'
import feeds from './feeds.json'

// Where the Health containers' release notes live — the same repo each tab
// passes to versionGap (lib/dashboard/image-repos.ts says why that matters).
// getbased and its relay are built on the box from pinned sources, so their
// Updates rows are the node base and these are not consulted for them;
// mcp-yazio is two projects in one image and is read from its env instead.
export const releases = releaseSources(feeds)
