import type { TabPayload } from '../../../lib/modules/tabs'
import type { manifest } from '../manifest'
import type { CleanupData } from './cleanup'
import type { DownloadsData } from './downloaders'
import type { ProwlarrData } from './indexer'
import type { RyotData } from './ryot'
import type { ArrData, RecyclarrData } from './wanted'

/**
 * A tab is a JOB; the services doing it are a switch inside the page.
 *
 * Seven tabs rather than the containers behind them, because several of those
 * containers are one job split across processes for reasons of the software's
 * rather than the reader's. Seerr, Sonarr and Radarr answer one question —
 * what should be here that isn't. qBittorrent, NZBGet and MeTube answer
 * another — what is coming down the wire. A tab each would make the reader
 * reassemble the job.
 *
 * The tab is the subject, the switch picks which implementation of it you are
 * looking at, and each option carries its own health dot so the choice is
 * informed before it is made.
 *
 * A service earns a switch option by having a PAGE — something to say beyond
 * its log; the sidecars above stay folded under the log of the tab they serve.
 */
export type Tabs = {
  jellyfin: object
  calibre: object
  ryot: RyotData
  wanted: {
    sonarr: ArrData
    radarr: ArrData
    recyclarr: RecyclarrData
  }
  indexer: ProwlarrData
  downloaders: DownloadsData
  cleanup: CleanupData
}

export type MediaData = TabPayload<typeof manifest, Tabs>
