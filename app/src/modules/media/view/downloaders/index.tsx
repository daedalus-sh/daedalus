import type { PageOption } from '../../../../lib/modules/pages'
import { MetubePage } from './metube'
import { NzbPage } from './nzbget'
import { QbtPage } from './qbittorrent'
import type { Downloaders } from './shared'
import { ShelfmarkPage } from './shelfmark'

/* ── Downloaders: qBittorrent, NZBGet, MeTube, Shelfmark ──────────────── */

// qBittorrent first: it is the one the *arrs reach for by default and the
// only one of the four whose state changes minute to minute. A client whose
// module is off is not offered. The boards draw the switch from these
// (lib/modules/tabs.ts `withOptions`).
export const DOWNLOADER_OPTIONS: readonly PageOption<Downloaders>[] = [
  {
    value: 'qbt',
    label: 'qBittorrent',
    dot: (d) => d.qbt.reachable,
    shown: (d) => d.available.qbt,
  },
  {
    value: 'nzb',
    label: 'NZBGet',
    dot: (d) => d.nzb.version !== null,
    shown: (d) => d.available.nzb,
  },
  {
    value: 'metube',
    label: 'MeTube',
    dot: (d) => d.metube.done !== null,
    shown: (d) => d.available.metube,
  },
  // Here rather than beside the shelf it fills — the manifest says why.
  {
    value: 'shelfmark',
    label: 'Shelfmark',
    dot: (d) => d.shelfmark.counts !== null,
    shown: (d) => d.available.shelfmark,
  },
]

export function DownloadersView({ d, option }: { d: Downloaders; option?: string }) {
  if (option === undefined) return <p>No download clients enabled.</p>
  return option === 'qbt' ? (
    <QbtPage d={d} />
  ) : option === 'nzb' ? (
    <NzbPage d={d} />
  ) : option === 'shelfmark' ? (
    <ShelfmarkPage d={d} />
  ) : (
    <MetubePage d={d.metube} />
  )
}
