import type { PageOption } from '@daedalus/ui/lib/modules/pages'
import type { Downloaders } from '@daedalus/ui/modules/media/view/downloaders/shared'
import type { Data } from './media.downloaders.data'
import { NzbPage } from './nzbget'
import { QbtPage } from './qbittorrent'

// qBittorrent's and NZBGet's places on the Downloaders switch: the category
// keeps the order, this page draws them (lib/modules/tabs.ts `withOptions`).
// The tunnel beside them is the category's, read from the same payload.
type Tab = Data & Pick<Downloaders, 'vpn'>

export const options: readonly PageOption<Tab>[] = [
  { value: 'qbt', label: 'qBittorrent', dot: (d) => d.qbt.reachable },
  { value: 'nzb', label: 'NZBGet', dot: (d) => d.nzb.version !== null },
]

export default function DownloadersSection({ data, option }: { data: Tab; option?: string }) {
  return option === 'nzb' ? <NzbPage d={data} /> : <QbtPage d={data} />
}
