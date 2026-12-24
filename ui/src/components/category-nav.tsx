import type { PageSpec } from '../lib/modules/manifest'
import { PageStateSoon, useFolds } from './parts/host'
import { BoardsSkeleton, ServiceHeadSkeleton } from './skeleton'

/**
 * The service header and the grid, sized to the page that is arriving.
 *
 * Sized per TAB where a tab says so: the module's own spans describe its
 * default tab, and a sibling laid out differently would reflow on arrival.
 *
 * The header is the same argument one level up. Almost every tab opens with
 * one, and without a placeholder for it the boards render at the top of the
 * page and are then pushed down by its height the instant the loader resolves.
 * `head: false` is the honest opt-out for the tabs whose subject is not a
 * service — see `TabSpec.head`.
 */
export function BoardsPlaceholder({ spec, tab }: { spec: PageSpec; tab: string }) {
  const t = spec.tabs.find((x) => x.id === tab)
  // Where the head folds into the page's last block, nothing stands here for it.
  const folds = useFolds()

  return (
    <>
      {t?.head !== false && !folds && <ServiceHeadSkeleton />}
      <PageStateSoon />
      <BoardsSkeleton spans={t?.boardSpans ?? spec.boardSpans} />
    </>
  )
}
