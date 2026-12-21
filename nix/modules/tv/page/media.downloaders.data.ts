// Media › Downloaders, the tv module's slice: qBittorrent and NZBGet, fed by
// the same *arrs into the same folder. Both are the controller's
// (`media.downloaders.qbittorrent`, `media.downloaders.nzbget`: the modules
// reader, through the module's declared calls in ../calls.nix, logging in to
// qBittorrent itself once per read): it fills each field this leaves as an
// unanswered read leaves it, the release gaps included. 6.1.6 removed the
// page's reads. MeTube, Shelfmark and the tunnel come from their own slices.

import type { ModuleCall, PageMeta } from '@daedalus/ui/lib/modules/pages'

const QBT = 'media.downloaders.qbittorrent'
const NZB = 'media.downloaders.nzbget'

/** Each call's controller input: the two halves are filled separately. */
export const input = {
  'qbittorrent-version': QBT,
  'qbittorrent-torrents': QBT,
  'qbittorrent-transfer': QBT,
  'qbittorrent-maindata': QBT,
  'nzbget-version': NZB,
  'nzbget-status': NZB,
  'nzbget-groups': NZB,
}

type Transfer = {
  name: string
  pct: number
  state: string
  down: number
  up: number
  /** Null for qBittorrent's "no estimate". */
  etaSeconds: number | null
  size: number
  active: boolean
  ratio: number
}

const none = null as number | null

export async function load(_call: ModuleCall, meta: PageMeta) {
  return {
    available: { qbt: true, nzb: true },
    qbt: {
      version: null as string | null,
      gap: meta.emptyGap,
      reachable: false,
      down: none,
      up: none,
      sessionDown: none,
      sessionUp: none,
      connection: null as string | null,
      freeBytes: none,
      transfers: [] as Transfer[],
      counts: { leeching: 0, seeding: 0, stalled: 0, errored: 0 },
    },
    nzb: {
      version: null as string | null,
      gap: meta.emptyGap,
      rate: none,
      remainingBytes: none,
      downloadedBytes: none,
      monthBytes: none,
      dayBytes: none,
      paused: false,
      standby: false,
      uptimeSeconds: none,
      downloadSeconds: none,
      freeBytes: none,
      // A provider whose subscription lapsed goes inactive, and everything
      // then looks like "the release is not on usenet".
      servers: [] as { id: number; active: boolean }[],
      groups: [] as { name: string; pct: number; remainingBytes: number }[],
    },
  }
}

/** The slice this file answers, for its view. */
export type Data = Awaited<ReturnType<typeof load>>
