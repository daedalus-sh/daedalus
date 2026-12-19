import type { PageOption } from '@daedalus/ui/lib/modules/pages'
import type { Data } from './media.downloaders.data'
import { ShelfmarkPage } from './shelfmark'

// Shelfmark's place on the Downloaders switch: the category keeps the order,
// this page draws it (lib/modules/tabs.ts `withOptions`).
export const options: readonly PageOption<Data>[] = [
  { value: 'shelfmark', label: 'Shelfmark', dot: (d) => d.shelfmark.counts !== null },
]

export default function ShelfmarkSection({ data }: { data: Data }) {
  return <ShelfmarkPage d={data} />
}
