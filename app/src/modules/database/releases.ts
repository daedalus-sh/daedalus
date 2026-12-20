import { releaseSources } from '../../lib/release-sources'
import feeds from './feeds.json'

// Where the Data containers' release notes live. `pg` itself is the stock
// postgres image, curated nowhere, and answers through its label like every
// other container nobody claimed — its release gap comes from postgresql.org
// instead (agent edge feed/live/vendors.rs). Garage publishes its releases on its
// own Forgejo, not GitHub, which mirrors only the tags.
export const releases = releaseSources(feeds)
