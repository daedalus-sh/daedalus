import { releaseSources } from '../../lib/release-sources'
import feeds from './feeds.json'

// Where the Gaming containers' release notes live. `factorio` is the ofsm
// image (its tag is ofsm's version), so its row reads ofsm's own releases;
// the game it wraps is Factorio's, which the tab reads from Wube (the wiki
// changelog: there is no GitHub release for it). The Minecraft server's GAME version is not the
// image's either — the tab reads Mojang and Paper for that. mc-monitor's
// image states no version label, so its notes are read without one, like
// the server image's.
export const releases = releaseSources(feeds)
